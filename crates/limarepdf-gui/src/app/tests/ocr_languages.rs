//! #228: the language OCR reads, chosen in the Recognise text tool and remembered, read by
//! the area tool too. One read with a language file says where to download it until the
//! file is added; a file that isn't one published is refused, and one changed since it was
//! added isn't read.

use super::ocr_area::{drag_box, scan, task_done, test_ctx};
use super::*;
use limarepdf_core::OcrLanguage;

/// An app with its settings in `dir`, [`scan`] open and the Recognise text tool shown.
fn app_in(ctx: &egui::Context, dir: &Path) -> App {
    let settings = Settings::from_file(Some(dir.join("settings.txt")));
    let mut app = App::with(settings, Recent::from_file(None));
    assert!(app.add_tab(ctx, scan(false), None, None, false));
    app.act(ctx, Act::Ocr);
    settle(&mut app, ctx);
    app
}

/// Whether the control called `name` is in the panel, and usable.
fn usable(tree: &egui::accesskit::TreeUpdate, name: &str) -> Option<bool> {
    let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name))?;
    Some(!n.1.is_disabled())
}

/// The language chosen is remembered. Korean, read with a language file, says where to
/// download it, with Recognise and the area tool greyed until it is added; a file that isn't
/// the one published is refused, and a language file changed since it was added isn't read.
/// Its file is removed with Remove language file.
#[test]
fn a_language_read_with_a_file_is_read_once_it_is_added() {
    let dir = std::env::temp_dir().join(format!("limarepdf-ocr-langs-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let ctx = test_ctx();
    let mut app = app_in(&ctx, &dir);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(app.settings.ocr_language, OcrLanguage::Latin);
    assert_eq!(usable(&tree, "Recognise"), Some(true));
    assert_eq!(usable(&tree, "Add language file…"), None);

    app.apply_panel(&ctx, Apply::OcrLanguage(OcrLanguage::Korean));
    let kept = Settings::from_file(Some(dir.join("settings.txt")));
    assert_eq!(kept.ocr_language, OcrLanguage::Korean);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Recognise"), Some(false));
    assert_eq!(usable(&tree, "Recognise an area"), Some(false));
    assert_eq!(usable(&tree, "Add language file…"), Some(true));
    assert!(node(&tree, "Download").is_some(), "no link to download it");
    let said = "Korean is read with a language file (13 MB): download it, then add it.";
    let said = (tree.nodes.iter()).any(|(_, n)| n.value().is_some_and(|l| l.starts_with(said)));
    assert!(said, "nothing says to download it");

    std::fs::create_dir_all(dir.join("picked")).unwrap();
    let picked = dir.join("picked").join("inference.onnx");
    std::fs::write(&picked, b"not a model").unwrap();
    app.add_ocr_language(&ctx, &picked);
    let (title, text) = message(&app);
    assert_eq!(title, "Language file not added");
    assert!(
        text.contains("isn't one of the language files LimarePDF reads"),
        "{text}"
    );
    app.dialog = Dialog::None;
    let kept = dir.join("ocr-languages").join("korean.onnx");
    assert!(!kept.exists(), "a file not the one published was kept");

    // The area tool reads Korean too, and a picture's Recognise text: each opens the tool,
    // which says how to add the file, as Make text editable does, rather than reading (#391).
    app.reveal(Section::Properties);
    app.act(&ctx, Act::Tool(Tool::OcrArea));
    drag_box(&mut app, &ctx, (2.0, 20.0), (286.0, 55.0));
    assert!(!app.busy, "read without its file");
    assert!(
        matches!(app.dialog, Dialog::None),
        "a message, not the tool"
    );
    assert_eq!(
        app.tabs[0].forms.task,
        Some(Section::Ocr),
        "the tool not shown"
    );
    app.reveal(Section::Properties);
    app.recognise_area(&ctx, (0, [2.0, 20.0, 286.0, 55.0], true));
    assert!(!app.busy, "a picture read without its file");
    assert_eq!(
        app.tabs[0].forms.task,
        Some(Section::Ocr),
        "the tool not shown"
    );

    // A file there, not checked until it is read, as when it was changed after being added.
    std::fs::create_dir_all(kept.parent().unwrap()).unwrap();
    std::fs::write(&kept, b"changed").unwrap();
    app.act(&ctx, Act::Ocr);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Recognise"), Some(true));
    click_named(&mut app, &ctx, "Recognise");
    task_done(&mut app, &ctx);
    let (_, text) = message(&app);
    let changed = "korean.onnx has changed since it was added: add the language file for Korean \
                   again";
    assert!(text.contains(changed), "{text}");
    let read = app.tabs[0].pdf.page_text(0);
    assert!(!read.contains("Ottawa"), "read anyway");
    app.dialog = Dialog::None;

    click_named(&mut app, &ctx, "Remove language file");
    assert!(!kept.exists(), "not removed");
    let said = toast(&app).expect("no toast");
    assert_eq!(said, "Removed the language file for Korean");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Add language file…"), Some(true));

    // Back to Latin letters, read with the model built in.
    app.apply_panel(&ctx, Apply::OcrLanguage(OcrLanguage::Latin));
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Recognise"), Some(true));
    let _ = std::fs::remove_dir_all(&dir);
}
