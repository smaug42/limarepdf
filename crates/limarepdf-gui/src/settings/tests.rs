use super::*;

fn file(name: &str) -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("limarepdf-settings-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("settings.txt")
}

/// Saved through the safe writer (R04): the file is replaced in one step, not written
/// into, so another name for the old file (a hard link) keeps the old contents.
#[test]
fn saved_in_one_step() {
    let f = file("one-step");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, "theme = dark\n").unwrap();
    let other = f.with_file_name("other.txt");
    std::fs::hard_link(&f, &other).unwrap();
    Settings::from_file(Some(f.clone())).save();
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "theme = dark\n");
    assert!(std::fs::read_to_string(&f)
        .unwrap()
        .starts_with("theme = dark\npage_colours = "));
    std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
}

#[test]
fn theme_is_saved_and_read_back() {
    use ThemePreference::{Dark, Light, System};
    let f = file("theme");
    assert_eq!(Settings::from_file(Some(f.clone())).theme, System);
    for t in [Dark, Light, System] {
        let mut s = Settings::from_file(Some(f.clone()));
        s.theme = t;
        s.save();
        assert_eq!(Settings::from_file(Some(f.clone())).theme, t);
    }
}

#[test]
fn page_colours_are_saved_and_read_back() {
    let f = file("page-colours");
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.page_look, PageLook::Fixed(PageColours::Normal));
    assert!(!s.pictures_too);
    for look in [
        PageLook::Automatic,
        PageLook::Fixed(PageColours::Dark),
        PageLook::Fixed(PageColours::HighContrast),
        PageLook::Fixed(PageColours::Sepia),
        PageLook::Fixed(PageColours::Normal),
    ] {
        let mut s = Settings::from_file(Some(f.clone()));
        s.page_look = look;
        s.pictures_too = !s.pictures_too;
        let too = s.pictures_too;
        s.save();
        let back = Settings::from_file(Some(f.clone()));
        assert_eq!((back.page_look, back.pictures_too), (look, too));
    }
    assert_eq!(PageLook::Automatic.mode(true), PageColours::Dark);
    assert_eq!(PageLook::Automatic.mode(false), PageColours::Normal);
}

#[test]
fn markup_colours_and_name_are_saved_and_read_back() {
    let f = file("markup");
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.highlight, s.line, s.author.as_deref()), (0, 0, None));
    let mut s = Settings::from_file(Some(f.clone()));
    s.highlight = 2;
    s.line = 1;
    s.author = Some(String::new());
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.highlight, s.line), (2, 1));
    assert_eq!(s.author(), "", "an empty name stays empty");
    std::fs::write(&f, "highlight_colour = 99\ncomment_name = Sam Lee\n").unwrap();
    let s = Settings::from_file(Some(f));
    assert_eq!(s.highlight, 0, "out of range falls back to the first");
    assert_eq!(s.author(), "Sam Lee");
}

#[test]
fn page_layout_is_saved_and_read_back() {
    let f = file("layout");
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.layout, s.cover), (Layout::Continuous, true));
    for (layout, cover) in [(Layout::Facing, false), (Layout::Single, true)] {
        let mut s = Settings::from_file(Some(f.clone()));
        s.layout = layout;
        s.cover = cover;
        s.save();
        let s = Settings::from_file(Some(f.clone()));
        assert_eq!((s.layout, s.cover), (layout, cover));
    }
}

#[test]
fn stamp_choices_are_saved_and_read_back() {
    let f = file("stamps");
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.stamp_name_date && s.stamp_pictures.is_empty());
    let mut s = Settings::from_file(Some(f.clone()));
    s.stamp_name_date = false;
    s.stamp_pictures = vec!["/a/b c.png".into(), "/d.jpg".into()];
    s.stamp_wordings = vec![
        ("PAID IN FULL".into(), StampColor::Green),
        ("COPY".into(), StampColor::Blue),
    ];
    s.save();
    let s = Settings::from_file(Some(f));
    assert!(!s.stamp_name_date);
    assert_eq!(
        s.stamp_pictures,
        [PathBuf::from("/a/b c.png"), "/d.jpg".into()]
    );
    assert_eq!(
        s.stamp_wordings,
        [
            ("PAID IN FULL".into(), StampColor::Green),
            ("COPY".into(), StampColor::Blue)
        ]
    );
}

#[test]
fn panels_and_docking_are_remembered() {
    let f = file("panels");
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.navigation_panel && s.inspector_panel && !s.controls_docked);
    let mut s = s;
    (s.navigation_panel, s.controls_docked) = (false, true);
    s.save();
    let s = Settings::from_file(Some(f));
    assert!(!s.navigation_panel && s.inspector_panel && s.controls_docked);
}

/// NEW-06: spelling is checked as one types unless turned off; the language chosen and
/// the words added are kept, the words in a file of their own.
#[test]
fn spelling_choices_and_added_words_are_remembered() {
    let f = file("spelling");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.spelling && s.spelling_language.is_none() && s.spelling_words().is_empty());
    (s.spelling, s.spelling_language) = (false, Some("fr".into()));
    s.save();
    let words = ["Limare".to_string(), "o'clocks".into()].into();
    s.save_spelling_words(&words);
    assert!(s.take_unsaved().is_none());
    let back = Settings::from_file(Some(f.clone()));
    assert!(!back.spelling);
    assert_eq!(back.spelling_language.as_deref(), Some("fr"));
    assert_eq!(back.spelling_words(), words);
    let list = std::fs::read_to_string(f.with_file_name("words.txt")).unwrap();
    assert_eq!(list, "Limare\no'clocks\n");
    assert_eq!(
        back.dictionaries_folder(),
        Some(f.with_file_name("dictionaries"))
    );
    assert_eq!(Settings::from_file(None).dictionaries_folder(), None);
}

/// ENH-36: page labels are used unless turned off, and the choice is kept.
#[test]
fn page_numbers_or_labels_are_remembered() {
    let f = file("page names");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.page_labels);
    s.page_labels = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).page_labels);
    std::fs::write(&f, "page_names = walrus\n").unwrap();
    assert!(Settings::from_file(Some(f)).page_labels);
}

/// ENH-41: planned features show unless turned off, and the choice is kept.
#[test]
fn planned_features_shown_or_hidden_are_remembered() {
    let f = file("planned");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.show_planned);
    s.show_planned = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).show_planned);
    std::fs::write(&f, "planned_features = walrus\n").unwrap();
    assert!(Settings::from_file(Some(f)).show_planned);
}

/// Page text edited a line at a time unless paragraphs are chosen (NEW-01), and the
/// choice is kept.
#[test]
fn paragraph_editing_chosen_is_remembered() {
    let f = file("paragraphs");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.paragraphs);
    s.paragraphs = true;
    s.save();
    assert!(Settings::from_file(Some(f.clone())).paragraphs);
    std::fs::write(&f, "text_editing = walrus\n").unwrap();
    assert!(!Settings::from_file(Some(f)).paragraphs);
}

/// Snap to objects is on unless turned off (NEW-08), and the choice is kept.
#[test]
fn snap_to_objects_is_remembered() {
    let f = file("snap");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.snap);
    s.snap = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).snap);
    std::fs::write(&f, "snap_to_objects = walrus\n").unwrap();
    assert!(Settings::from_file(Some(f)).snap);
}

/// #242: the units are the region's until chosen, and the choice is kept.
#[test]
fn the_units_chosen_are_remembered() {
    use crate::units::Unit;
    let f = file("units");
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.units, None);
    for u in Unit::ALL {
        s.units = Some(u);
        s.save();
        assert_eq!(Settings::from_file(Some(f.clone())).units, Some(u));
    }
    std::fs::write(&f, "units = furlongs\n").unwrap();
    assert_eq!(Settings::from_file(Some(f.clone())).units, None);
    // The rulers hidden until shown.
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.rulers);
    s.rulers = true;
    s.save();
    assert!(Settings::from_file(Some(f.clone())).rulers);
    std::fs::write(&f, "rulers = walrus\n").unwrap();
    assert!(!Settings::from_file(Some(f.clone())).rulers);
    // The grid hidden, at the units' spacing and not snapped to, until set.
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.grid && !s.snap_grid);
    assert_eq!((s.grid_spacing, s.grid_divisions), (None, None));
    (s.grid, s.snap_grid) = (true, true);
    (s.grid_spacing, s.grid_divisions) = (Some(36.0), Some(3));
    s.save();
    let kept = Settings::from_file(Some(f.clone()));
    assert!(kept.grid && kept.snap_grid);
    let lines = (kept.grid_spacing, kept.grid_divisions);
    assert_eq!(lines, (Some(36.0), Some(3)));
    let odd = "grid_spacing = 0\ngrid_divisions = 500\nsnap_to_grid = walrus\n";
    std::fs::write(&f, odd).unwrap();
    let s = Settings::from_file(Some(f.clone()));
    let lines = (s.grid_spacing, s.grid_divisions, s.snap_grid);
    assert_eq!(lines, (None, None, false));
    // The guides shown until hidden.
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.guides);
    s.guides = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).guides);
    std::fs::write(&f, "guides = walrus\n").unwrap();
    assert!(Settings::from_file(Some(f)).guides);
}

/// The band's commands full unless made compact, and the desktop's accent unless
/// LimarePDF's is chosen; both kept.
#[test]
fn compact_commands_and_the_accent_are_remembered() {
    let f = file("commands");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.compact_commands);
    assert_eq!(s.accent, Accent::Desktop);
    (s.compact_commands, s.accent) = (true, Accent::LimarePdf);
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.compact_commands);
    assert_eq!(s.accent, Accent::LimarePdf);
    std::fs::write(&f, "commands = walrus\naccent_colour = walrus\n").unwrap();
    let s = Settings::from_file(Some(f));
    assert!(!s.compact_commands);
    assert_eq!(s.accent, Accent::Desktop);
}

/// ENH-45: the Full interface unless Minimal is chosen, the choice kept both ways; a
/// missing or unknown value is Full.
#[test]
fn the_interface_is_remembered() {
    let f = file("interface");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.minimal);
    s.minimal = true;
    s.save();
    let text = std::fs::read_to_string(&f).unwrap();
    assert!(text.contains("interface = minimal\n"), "{text}");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.minimal);
    s.minimal = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).minimal);
    for text in [
        "interface = full\n",
        "interface = walrus\n",
        "interface = Minimal\n",
    ] {
        std::fs::write(&f, text).unwrap();
        assert!(!Settings::from_file(Some(f.clone())).minimal, "{text}");
    }
    std::fs::write(&f, "interface = minimal\n").unwrap();
    assert!(Settings::from_file(Some(f)).minimal);
}

/// NEW-14: the size of Organise's cards is kept, within its range; nonsense gives the
/// default.
#[test]
fn the_organise_size_is_remembered() {
    let f = file("organise");
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.organise_zoom, ORGANISE_ZOOM);
    s.organise_zoom = 0.31;
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.organise_zoom, 0.31);
    std::fs::write(&f, "organise_size = 900\n").unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.organise_zoom, ORGANISE_MAX);
    std::fs::write(&f, "organise_size = walrus\n").unwrap();
    let s = Settings::from_file(Some(f));
    assert_eq!(s.organise_zoom, ORGANISE_ZOOM);
}

/// L-03: a size that isn't a finite number (not a number, infinity, or one too big to
/// hold) is the default, as nonsense is, for Organise's cards, a panel and the window.
#[test]
fn a_size_that_isn_t_a_finite_number_is_the_default() {
    let f = file("not-finite");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    for v in ["NaN", "nan", "inf", "-inf", "1e40"] {
        let lines = format!("organise_size = {v}\npanel_width = side {v}\nwindow = {v} x {v}\n");
        std::fs::write(&f, lines).unwrap();
        let s = Settings::from_file(Some(f.clone()));
        assert_eq!(s.organise_zoom, ORGANISE_ZOOM, "organise_size = {v}");
        assert!(s.panel_widths.is_empty(), "panel_width = side {v}");
        assert_eq!(s.window, WINDOW_DEFAULT, "window = {v} x {v}");
    }
}

/// ENH-14 and ENH-47: the printer last printed to, the paper last printed on with each
/// printer, a name with spaces too, the orientation and the scale are remembered; a
/// custom scale out of range is brought into it, and anything unreadable is the default.
#[test]
fn print_choices_are_remembered() {
    let f = file("print");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.print_papers.is_empty() && s.print_printer.is_none());
    s.print_printer = Some("Office laser".into());
    assert_eq!(s.print_orientation, Orientation::Automatic);
    assert_eq!(s.print_scale, Scale::ShrinkOversized);
    let papers = &mut s.print_papers;
    papers.insert("Office laser".into(), "iso_a4_210x297mm".into());
    papers.insert("Hall".into(), "na_legal_8.5x14in".into());
    s.print_orientation = Orientation::Landscape;
    s.print_scale = Scale::Custom(65);
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.print_printer.as_deref(), Some("Office laser"));
    assert_eq!(s.print_papers["Office laser"], "iso_a4_210x297mm");
    assert_eq!(s.print_papers["Hall"], "na_legal_8.5x14in");
    assert_eq!(s.print_orientation, Orientation::Landscape);
    assert_eq!(s.print_scale, Scale::Custom(65));
    for (value, scale) in [
        ("fit", Scale::Fit),
        ("actual", Scale::ActualSize),
        ("shrink", Scale::ShrinkOversized),
        ("900", Scale::Custom(MAX_PERCENT)),
        ("0", Scale::Custom(1)),
        ("walrus", Scale::ShrinkOversized),
    ] {
        std::fs::write(&f, format!("print_scale = {value}\n")).unwrap();
        let s = Settings::from_file(Some(f.clone()));
        assert_eq!(s.print_scale, scale, "{value}");
    }
    std::fs::write(&f, "print_orientation = sideways\nprint_paper = A4\n").unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.print_orientation, Orientation::Automatic);
    assert!(s.print_papers.is_empty());
    // NEW-05: the pages a sheet, their order and borders; a count that can't be printed
    // is one a sheet.
    let mut s = s;
    assert_eq!(s.print_per_sheet, PerSheet::default());
    s.print_per_sheet = PerSheet {
        pages: 6,
        order: PageOrder::DownFromRight,
        borders: true,
    };
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.print_per_sheet.pages, 6);
    assert_eq!(s.print_per_sheet.order, PageOrder::DownFromRight);
    assert!(s.print_per_sheet.borders);
    let odd = "print_pages_per_sheet = 5\nprint_page_order = sideways\nprint_borders = 1\n";
    std::fs::write(&f, odd).unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.print_per_sheet, PerSheet::default());
    // The booklet and its binding; anything else read is no booklet, bound on the left.
    let mut s = s;
    assert!(!s.print_booklet && s.print_binding == Binding::Left);
    s.print_booklet = true;
    s.print_binding = Binding::Right;
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.print_booklet && s.print_binding == Binding::Right);
    std::fs::write(&f, "print_booklet = yes\nprint_binding = top\n").unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert!(!s.print_booklet && s.print_binding == Binding::Left);
    // Reduce file size's quality (ENH-19); anything else read is Print.
    use limarepdf_core::PictureQuality as Q;
    let mut s = s;
    assert_eq!(s.reduce_quality, Q::Print);
    for q in Q::ALL {
        s.reduce_quality = q;
        s.save();
        assert_eq!(Settings::from_file(Some(f.clone())).reduce_quality, q);
    }
    std::fs::write(&f, "reduce_quality = tiny\n").unwrap();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.reduce_quality, Q::Print);
    // Copy fields to other pages' choice (#402): the same field until separate is chosen.
    assert!(!s.copy_fields_separate);
    s.copy_fields_separate = true;
    s.save();
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.copy_fields_separate);
    s.copy_fields_separate = false;
    s.save();
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(!s.copy_fields_separate);
    // Export form data's format (#233, #428): FDF until another is chosen, and anything
    // else read.
    use limarepdf_core::DataFormat;
    assert_eq!(s.form_data_format, DataFormat::Fdf);
    for format in [DataFormat::Xfdf, DataFormat::Csv, DataFormat::Text] {
        s.form_data_format = format;
        s.save();
        s = Settings::from_file(Some(f.clone()));
        assert_eq!(s.form_data_format, format);
    }
    std::fs::write(&f, "form_data_format = xls\n").unwrap();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.form_data_format, DataFormat::Fdf);
    // The Recognise text tool's language (#228); anything else read is Latin letters.
    use limarepdf_core::OcrLanguage;
    assert_eq!(s.ocr_language, OcrLanguage::Latin);
    for l in OcrLanguage::ALL {
        s.ocr_language = l;
        s.save();
        assert_eq!(Settings::from_file(Some(f.clone())).ocr_language, l);
    }
    std::fs::write(&f, "ocr_language = hebrew\n").unwrap();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.ocr_language, OcrLanguage::Latin);
    // Its fonts for editable text (#349): any by default, and anything else read too.
    use limarepdf_core::EditableFonts;
    assert_eq!(s.ocr_fonts, EditableFonts::Any);
    for fonts in [EditableFonts::Standard, EditableFonts::Any] {
        s.ocr_fonts = fonts;
        s.save();
        assert_eq!(Settings::from_file(Some(f.clone())).ocr_fonts, fonts);
    }
    std::fs::write(&f, "ocr_fonts = some\n").unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.ocr_fonts, EditableFonts::Any);
    let folder = s.ocr_languages_folder();
    assert_eq!(folder, Some(f.with_file_name("ocr-languages")));
}

/// ENH-49: the documents folder set in Settings is kept, spaces and all; none set, or an
/// empty one read, is the folder last used.
#[test]
fn the_documents_folder_is_remembered() {
    let f = file("folder");
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.folder, None);
    s.folder = Some("/home/me/My documents".into());
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.folder, Some(PathBuf::from("/home/me/My documents")));
    std::fs::write(&f, "documents_folder = \n").unwrap();
    assert_eq!(Settings::from_file(Some(f)).folder, None);
}

/// The timestamp server (#249), none at first, and the signing window's tick box, on
/// until it is left unticked.
#[test]
fn the_timestamp_server_and_its_tick_box_are_remembered() {
    let f = file("timestamp");
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(
        (s.timestamp_server.as_str(), s.timestamp_signatures),
        ("", true)
    );
    s.timestamp_server = "http://timestamp.example/tsr\nsecond line".into();
    s.timestamp_signatures = false;
    s.save();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.timestamp_server, "http://timestamp.example/tsr");
    assert!(!s.timestamp_signatures);
    s.timestamp_server.clear();
    s.save();
    let s = Settings::from_file(Some(f));
    assert_eq!(s.timestamp_server, "");
}

#[test]
fn pinned_tools_and_field_highlights_are_remembered() {
    let f = file("pins");
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.keep_tools.is_empty() && s.fields_shown);
    let mut s = s;
    s.keep_tools = vec![Tool::Stamp, Tool::Redact];
    s.fields_shown = false;
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.keep_tools, [Tool::Stamp, Tool::Redact]);
    assert!(!s.fields_shown);
    // Unknown names, tools that can't be pinned (the Note tool no longer can) and
    // repeats are left out.
    let line = "keep_tool_active = stamp, walrus, , stamp, pen, note, line\n";
    std::fs::write(&f, line).unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.keep_tools, [Tool::Stamp, Tool::Line]);
    assert!(s.fields_shown);
    // Every placing tool has a name of its own.
    for t in Tool::PLACING {
        assert_eq!(Tool::from_key(t.key()), Some(t));
    }
}

#[test]
fn recovery_copies_are_on_unless_turned_off() {
    let f = file("recovery");
    assert!(Settings::from_file(Some(f.clone())).recovery);
    let mut s = Settings::from_file(Some(f.clone()));
    s.recovery = false;
    s.save();
    assert!(!Settings::from_file(Some(f.clone())).recovery);
    std::fs::write(&f, "recovery_copies = maybe\n").unwrap();
    assert!(Settings::from_file(Some(f)).recovery);
}

#[test]
fn window_size_is_saved_and_read_back() {
    let f = file("window");
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.window, s.window_maximized), (WINDOW_DEFAULT, false));
    let mut s = Settings::from_file(Some(f.clone()));
    s.keep_window(Some([1400.4, 900.0]), false);
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.window, s.window_maximized), ([1400.0, 900.0], false));
    // While maximized, the size from before is kept, so un-maximizing gives it back.
    let mut s = Settings::from_file(Some(f.clone()));
    s.keep_window(Some([2560.0, 1400.0]), true);
    s.save();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!((s.window, s.window_maximized), ([1400.0, 900.0], true));
    // A window too small to be real (minimized, say) leaves the size as it was.
    let mut s = Settings::from_file(Some(f.clone()));
    s.keep_window(Some([0.0, 0.0]), false);
    s.keep_window(None, false);
    assert_eq!((s.window, s.window_maximized), ([1400.0, 900.0], false));
}

/// ENH-08 (batch 39): the widths given to the inspector and the side panel's views are
/// saved and read back, each by its panel; widths that aren't real are left out.
#[test]
fn panel_widths_are_saved_and_read_back() {
    let f = file("panel-widths");
    let s = Settings::from_file(Some(f.clone()));
    assert!(s.panel_widths.is_empty());
    let mut s = Settings::from_file(Some(f.clone()));
    s.keep_width("inspector", 312.4);
    s.keep_width("side-comments", 260.0);
    let s = Settings::from_file(Some(f.clone()));
    let widths: Vec<(&str, f32)> = (s.panel_widths.iter())
        .map(|(k, v)| (k.as_str(), *v))
        .collect();
    assert_eq!(widths, [("inspector", 312.0), ("side-comments", 260.0)]);
    let lines = "panel_width = side 12\npanel_width = side-search wide\n\
                     panel_width = inspector NaN\npanel_width = side-bookmarks 180\n";
    std::fs::write(&f, lines).unwrap();
    let s = Settings::from_file(Some(f));
    let widths: Vec<&str> = s.panel_widths.keys().map(String::as_str).collect();
    assert_eq!(widths, ["side-bookmarks"]);
}

#[test]
fn bad_window_sizes_are_ignored_or_clamped() {
    let f = file("window-bad");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    for bad in [
        "window = big",
        "window = 1400",
        "window = 1400 x",
        "window = NaN x 900",
        "window = inf x 900",
        "window = 1400 x -900",
        "window = 10 x 10",
    ] {
        std::fs::write(&f, format!("{bad}\nwindow_maximized = maybe\n")).unwrap();
        let s = Settings::from_file(Some(f.clone()));
        assert_eq!(
            (s.window, s.window_maximized),
            (WINDOW_DEFAULT, false),
            "{bad}"
        );
    }
    std::fs::write(&f, "window = 300 x 100000\nwindow_maximized = true\n").unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.window, [WINDOW_MIN[0], WINDOW_MAX[1]]);
    assert!(s.window_maximized);
    let mut s = Settings::from_file(Some(f.clone()));
    s.keep_window(Some([9000.0, 200.0]), false);
    assert_eq!(s.window, [WINDOW_MAX[0], WINDOW_MIN[1]]);
}

/// #231: the look each kind of new form field is given (Use this look for new fields) is
/// kept between runs; a line that isn't one gives none.
#[test]
fn new_fields_looks_are_kept() {
    use limarepdf_core::{Align, BorderStyle, ButtonMark, FieldFont, FieldLook, NewField};
    let f = file("field-looks");
    let mut s = Settings::from_file(Some(f.clone()));
    assert!(s.field_look(NewField::Text).is_none());
    let text = NewLook {
        look: FieldLook {
            font: FieldFont::Courier,
            size: 14.0,
            text_color: [0.0, 0.2, 1.0],
            border_color: Some([1.0, 0.0, 0.0]),
            fill_color: None,
            border_width: 2.5,
            border_style: BorderStyle::Dashed,
            align: Align::Centre,
        },
        mark: None,
    };
    let check = NewLook {
        look: FieldLook {
            font: FieldFont::Other("Zapf Dingbats".into()),
            size: 0.0,
            text_color: [0.0; 3],
            border_color: None,
            fill_color: Some([0.9, 0.9, 1.0]),
            border_width: 1.0,
            border_style: BorderStyle::Inset,
            align: Align::Left,
        },
        mark: Some(ButtonMark::Star),
    };
    s.set_field_look(NewField::Text, text.clone());
    s.set_field_look(NewField::Checkbox, check.clone());
    let back = Settings::from_file(Some(f.clone()));
    assert_eq!(back.field_look(NewField::Text), Some(&text));
    assert_eq!(back.field_look(NewField::Checkbox), Some(&check));
    assert_eq!(back.field_look(NewField::Radio), None);
    let good = "size=14 text=0,0,0 border=none fill=none width=1 style=solid align=left \
                    mark=none font=Helvetica";
    std::fs::write(&f, format!("field_look = list {good}\n")).unwrap();
    assert!(Settings::from_file(Some(f.clone()))
        .field_look(NewField::List)
        .is_some());
    for bad in [
        "field_look = walrus",
        "field_look = list size=14",
        &format!("field_look = list {}", good.replace("size=14", "size=-3")),
        &format!("field_look = list {}", good.replace("width=1", "width=99")),
        &format!("field_look = list {}", good.replace("=0,0,0", "=0,2,0")),
        &format!("field_look = list {}", good.replace("=left", "=both")),
    ] {
        std::fs::write(&f, format!("{bad}\n")).unwrap();
        let s = Settings::from_file(Some(f.clone()));
        assert_eq!(s.field_look(NewField::List), None, "{bad}");
    }
    std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
}

/// The look new redaction marks are given, lists of redaction codes and search patterns
/// of your own are saved and read back (#253, #254); lines that can't be are left out,
/// and an installed family is kept by name until the installed fonts are read.
#[test]
fn redaction_looks_codes_and_patterns_are_saved_and_read_back() {
    let f = file("redaction");
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.redact_look, RedactLook::default());
    assert!(s.redact_codes.is_empty() && s.patterns.is_empty());
    let mut s = Settings::from_file(Some(f.clone()));
    s.redact_look = RedactLook {
        fill: None,
        text: "(b)(6) withheld".into(),
        font: limarepdf_core::FontChoice {
            family: Family::Courier,
            bold: true,
            italic: false,
        },
        size: 9.5,
        fit: false,
        color: [0.0, 0.5, 1.0],
        align: Align::Right,
        repeat: true,
    };
    let codes = vec![("A1".into(), "Advice".into()), ("A2".into(), String::new())];
    s.redact_codes = vec![CodeList {
        name: "Ours".into(),
        codes,
    }];
    s.patterns = vec![OwnPattern::read("shape\tPlate\t@@-####").unwrap()];
    let want = (s.redact_look.clone(), s.redact_codes.clone());
    let patterns = s.patterns.clone();
    s.save();
    let back = Settings::from_file(Some(f.clone()));
    assert_eq!((back.redact_look, back.redact_codes), want);
    assert_eq!(back.patterns, patterns);
    // A code before any list, a colour past 1, a size too big, a shape with nothing
    // wild: each left out.
    let good = "fill=1,0,0 text=1,1,1 size=12 fit=true align=centre repeat=false \
                    bold=false italic=false font=Helvetica";
    let look = |from, to| format!("redaction_look = {}", good.replace(from, to));
    let bad = [
        "redaction_code = A1".to_string(),
        look("fill=1,0,0", "fill=2,0,0"),
        look("size=12", "size=999"),
        "search_pattern = shape\tNo wild\tabc".into(),
    ];
    std::fs::write(&f, bad.join("\n")).unwrap();
    let s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.redact_look, RedactLook::default());
    assert!(s.redact_codes.is_empty() && s.patterns.is_empty());
    // An installed family: Helvetica, and its name kept, until the fonts are read.
    let caveat = good.replace("Helvetica", "Caveat");
    std::fs::write(&f, format!("redaction_look = {caveat}\n")).unwrap();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.redact_look.font.family, Family::Helvetica);
    s.save();
    let mut s = Settings::from_file(Some(f.clone()));
    assert_eq!(s.redact_family.as_deref(), Some("Caveat"));
    // Caveat, one of the test fonts, is there once they are added, whatever ran before.
    crate::font_list::test_family("Caveat");
    let _ = limarepdf_core::typefaces();
    s.find_redact_family();
    let named = s.redact_look.font.typeface().map(|t| t.name.clone());
    assert_eq!(named.as_deref(), Some("Caveat"));
    assert!(s.redact_family.is_none());
    std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
}

#[test]
fn unknown_lines_are_ignored() {
    let f = file("junk");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, "colour = blue\nnot a setting\ntheme = dark\n").unwrap();
    assert_eq!(Settings::from_file(Some(f)).theme, ThemePreference::Dark);
}
