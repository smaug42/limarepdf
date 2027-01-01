//! #245: file-attachment comments, as Acrobat's Attach File. The Attach file tool puts the
//! file chosen where the page is clicked; the inspector shows its file, sets its icon and
//! description, and opens or saves the file; a double-click on its icon opens it, and the
//! page's and the cards' right-click menus open and save it. Opening (the plan's Q2): a PDF
//! in a tab of its own; programs, scripts and files with no type never, only saved; any other
//! file after a warning, every time, written read-only into the run's own folder, which goes
//! when LimarePDF closes. Nothing is ever started: what would be opened is recorded.

use super::align::{click_item, listed};
use super::form_props::{choose, click_in, in_inspector, usable};
use super::review::{blank, calm, card, comments_tab, named, right_click, steps, tap, test_ctx};
use super::review_status::{annot, on_page, right_click_at};
use super::*;
use crate::launch::{Launched, LAUNCHED};
use crate::opened::{Opened, WARNING};
use egui::accesskit::{Role, TreeUpdate};
use limarepdf_core::{AnnotKind, MAX_ATTACHED};
use lopdf::{Object, StringFormat};

/// The attachments' colour in these tests.
const BLUE: [f32; 3] = [0.2, 0.4, 0.9];
/// What the attached spreadsheet holds.
const BUDGET: &[u8] = b"walrus,1\nseal,2\n";

/// A folder of its own for test `name`, empty; removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "limarepdf-test-attach-{name}-{}",
            std::process::id()
        ));
        Self::clear(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Remove `dir`, the read-only files in it too.
    fn clear(dir: &Path) {
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A file `name` in it holding `bytes`; its path.
    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.0.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        Self::clear(&self.0);
    }
}

/// A page with the file `name` holding `bytes` attached at (200, 200) by "Tester"; its id.
fn attached(name: &str, bytes: &[u8]) -> (Pdf, (u32, u16)) {
    let mut pdf = blank(1);
    let id = (pdf.add_attachment(0, (200.0, 200.0), BLUE, name, bytes, "Tester")).unwrap();
    (pdf, id)
}

/// An app with one tab of `pdf`, its opened files kept in `scratch`; the window settled.
fn app_of(ctx: &egui::Context, pdf: Pdf, scratch: &Scratch) -> App {
    let mut app = App::with(Settings::from_file(None), Recent::from_file(None));
    app.opened = Opened::in_folder(scratch.0.join("temp"));
    std::fs::create_dir_all(scratch.0.join("temp")).unwrap();
    assert!(app.add_tab(ctx, pdf, None, None, false));
    settle(&mut app, ctx);
    app
}

/// Select comment `id` on page 1 with the read tool, as a click on it does; settled.
fn select(app: &mut App, ctx: &egui::Context, id: (u32, u16)) {
    app.tabs[app.active].ed.selection = Selection::Annot { page: 0, id };
    settle(app, ctx);
}

/// What was asked to be opened or shown, taken.
fn launched() -> Vec<Launched> {
    LAUNCHED.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

/// Whether the warning before opening an attached file is up.
fn warned(app: &App) -> bool {
    matches!(&app.dialog, Dialog::OpenAttached(..))
}

/// A click at `p`, the window drawn 1400 points wide, then settled.
fn click_at_point(app: &mut App, ctx: &egui::Context, p: egui::Pos2) -> TreeUpdate {
    window(app, ctx, 1400.0, vec![egui::Event::PointerMoved(p)]);
    window(app, ctx, 1400.0, vec![press(p, true)]);
    window(app, ctx, 1400.0, vec![press(p, false)]);
    settle(app, ctx)
}

/// Esc, as a list or menu is closed with.
fn escape(app: &mut App, ctx: &egui::Context) {
    let esc = key_with(Key::Escape, Default::default());
    window(app, ctx, 1400.0, vec![esc]);
}

/// Whether a label in `tree` says `text` exactly.
fn says(tree: &TreeUpdate, text: &str) -> bool {
    (tree.nodes.iter()).any(|(_, n)| n.role() == Role::Label && n.value() == Some(text))
}

/// The Attach file tool: a click on the page opens the file chooser, and the file chosen is
/// attached there, its icon centred on the click, holding the file's bytes under its name,
/// selected, one undo step; the tool then goes back to the read tool, as the Note tool does.
/// The chooser cancelled adds nothing, and the tool stays.
#[test]
fn the_attach_tool_puts_the_chosen_file_where_clicked_and_selects_it() {
    let ctx = test_ctx();
    let scratch = Scratch::new("tool");
    let mut app = app_of(&ctx, blank(1), &scratch);
    let file = scratch.file("budget.xlsx", BUDGET);
    app.act(&ctx, Act::Tool(Tool::Attach));
    settle(&mut app, &ctx);
    let (min, k) = page_on_screen(&mut app, &ctx);
    let p = min + egui::vec2(300.0, 400.0) * k;
    // Cancelled: nothing.
    let before = steps(&app);
    click_at_point(&mut app, &ctx, p);
    assert!(app.tabs[0].pdf.annotations().is_empty(), "added");
    assert_eq!(steps(&app), before);
    assert_eq!(app.tabs[0].ed.tool, Tool::Attach, "the tool went");
    tests::PICK_FILE.with(|f| f.set(Some(file)));
    click_at_point(&mut app, &ctx, p);
    let list = app.tabs[0].pdf.annotations();
    assert_eq!(list.len(), 1, "{list:?}");
    let a = &list[0];
    assert_eq!(a.kind, AnnotKind::Attachment);
    let file = a.file.as_ref().map(|f| f.name.as_str());
    assert_eq!(file, Some("budget.xlsx"));
    assert_eq!(a.contents, "budget.xlsx", "not described by its name");
    assert_eq!(a.author, app.tabs[0].ed.author);
    let centre = ((a.bbox[0] + a.bbox[2]) / 2.0, (a.bbox[1] + a.bbox[3]) / 2.0);
    assert!(
        (centre.0 - 300.0).abs() < 1.0 && (centre.1 - 400.0).abs() < 1.0,
        "{centre:?}"
    );
    let (name, bytes) = app.tabs[0].pdf.attached_file(a.id).unwrap();
    assert_eq!((name.as_str(), bytes.as_slice()), ("budget.xlsx", BUDGET));
    assert_eq!(steps(&app), before + 1, "not one step");
    assert_eq!(app.tabs[0].ed.selection.annot(), Some((0, a.id)));
    assert_eq!(app.tabs[0].ed.tool, Tool::Read);
}

/// A file larger than LimarePDF attaches is refused before it is read, saying why, with
/// nothing added (a sparse file: it takes no room).
#[test]
fn a_file_too_large_is_refused_before_it_is_read() {
    let ctx = test_ctx();
    let scratch = Scratch::new("large");
    let mut app = app_of(&ctx, blank(1), &scratch);
    let file = scratch.file("huge.bin", b"");
    let f = std::fs::OpenOptions::new().write(true).open(&file).unwrap();
    f.set_len(MAX_ATTACHED + 1).unwrap();
    drop(f);
    app.act(&ctx, Act::Tool(Tool::Attach));
    settle(&mut app, &ctx);
    let (min, k) = page_on_screen(&mut app, &ctx);
    tests::PICK_FILE.with(|f| f.set(Some(file)));
    click_at_point(&mut app, &ctx, min + egui::vec2(300.0, 400.0) * k);
    assert!(app.tabs[0].pdf.annotations().is_empty(), "attached");
    let said = match &app.dialog {
        Dialog::Message(_, text) => text.clone(),
        _ => String::new(),
    };
    let why = said.contains("huge.bin") && said.contains("256 MB");
    assert!(why, "{said:?}");
}

/// The inspector names the file and its size; its Icon list offers Acrobat's four icons,
/// the push pin first, and sets it as one undo step; its Description is the comment's text.
#[test]
fn the_inspector_shows_the_file_and_sets_its_icon_as_one_step() {
    let ctx = test_ctx();
    let scratch = Scratch::new("inspector");
    let (pdf, id) = attached("budget.xlsx", BUDGET);
    let mut app = app_of(&ctx, pdf, &scratch);
    select(&mut app, &ctx, id);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(says(&tree, "budget.xlsx · 1 KB"), "the file isn't named");
    assert!(in_inspector(&tree, "Description").is_some());
    assert_eq!(usable(&tree, "Open file"), Some(true));
    assert_eq!(usable(&tree, "Save file…"), Some(true));
    click_in(&mut app, &ctx, "Icon");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let shown: Vec<f64> = ["Push pin", "Paperclip", "Graph", "Tag"]
        .iter()
        .map(|n| node(&tree, n).unwrap_or_else(|| panic!("no {n}")).0.min.y as f64)
        .collect();
    assert!(shown.is_sorted(), "not in the plan's order: {shown:?}");
    escape(&mut app, &ctx);
    let before = steps(&app);
    choose(&mut app, &ctx, "Icon", "Paperclip");
    settle(&mut app, &ctx);
    assert_eq!(annot(&app, id).name, "Paperclip");
    assert_eq!(steps(&app), before + 1, "not one step");
}

/// Save file… writes the attached file where the chooser says, as it is in the document,
/// in the background as Save image does, and says where.
#[test]
fn save_file_writes_the_attached_file_where_chosen() {
    let ctx = test_ctx();
    let scratch = Scratch::new("save");
    let (pdf, id) = attached("budget.xlsx", BUDGET);
    let mut app = app_of(&ctx, pdf, &scratch);
    select(&mut app, &ctx, id);
    let to = scratch.0.join("saved.xlsx");
    tests::SAVE_AS.with(|f| f.set(Some(to.clone())));
    click_in(&mut app, &ctx, "Save file…");
    wait_for(&mut app, &ctx, |a| !a.busy);
    let said = match &app.dialog {
        Dialog::Message(_, m) => m.clone(),
        _ => String::new(),
    };
    assert!(said.contains("saved.xlsx"), "{said:?}");
    assert_eq!(std::fs::read(&to).unwrap(), BUDGET);
    assert!(!app.tabs[0].unsaved(), "the document changed");
    assert!(launched().is_empty());
}

/// Q2: Open file warns first, every time, with Open or Cancel. Cancel opens nothing; Open
/// writes the file read-only into the run's own folder and opens it with the system's app.
#[test]
fn opening_a_file_warns_every_time_then_opens_a_read_only_copy() {
    let ctx = test_ctx();
    let scratch = Scratch::new("open");
    let (pdf, id) = attached("budget.xlsx", BUDGET);
    let mut app = app_of(&ctx, pdf, &scratch);
    launched();
    select(&mut app, &ctx, id);
    click_in(&mut app, &ctx, "Open file");
    assert!(warned(&app), "no warning");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    let text: String = (tree.nodes.iter())
        .filter_map(|(_, n)| n.value())
        .collect::<Vec<_>>()
        .join(" ");
    assert!(text.contains(WARNING), "the warning isn't said");
    assert!(text.contains("budget.xlsx"), "the file isn't named");
    click_named(&mut app, &ctx, "Cancel");
    settle(&mut app, &ctx);
    assert!(!warned(&app));
    assert!(launched().is_empty(), "opened at Cancel");
    for _ in 0..2 {
        click_in(&mut app, &ctx, "Open file");
        assert!(warned(&app), "not warned again");
        click_named(&mut app, &ctx, "Open");
        settle(&mut app, &ctx);
        let opened = launched();
        let [Launched::Opened(path)] = opened.as_slice() else {
            panic!("{opened:?}");
        };
        assert_eq!(std::fs::read(path).unwrap(), BUDGET);
        assert!(std::fs::metadata(path).unwrap().permissions().readonly());
        assert_eq!(path.file_name().unwrap(), "budget.xlsx");
        let folder = app.opened.folder().expect("the run's folder");
        assert!(path.starts_with(folder) && folder.starts_with(scratch.0.join("temp")));
    }
}

/// What the last toast said.
fn toast(app: &App) -> String {
    app.toasts.last().map_or(String::new(), |t| t.text.clone())
}

/// Two clicks at `p` in a row, a double-click; settled.
fn double_click_at(app: &mut App, ctx: &egui::Context, p: egui::Pos2) {
    let moved = egui::Event::PointerMoved(p);
    let click = || vec![moved.clone(), press(p, true), press(p, false)];
    window(app, ctx, 1400.0, click());
    window(app, ctx, 1400.0, click());
    settle(app, ctx);
}

/// Q2: programs, scripts and files with no type are never opened: Open file is greyed,
/// saying why, and isn't in the right-click menu; a double-click on the icon says why;
/// Save file… still saves them.
#[test]
fn programs_scripts_and_files_with_no_type_are_only_saved() {
    let ctx = test_ctx();
    let scratch = Scratch::new("programs");
    for name in ["setup.exe", "install.sh", "README"] {
        let (pdf, id) = attached(name, b"walrus");
        let mut app = app_of(&ctx, pdf, &scratch);
        launched();
        select(&mut app, &ctx, id);
        let tree = settled_at(&mut app, &ctx, 1400.0);
        assert_eq!(usable(&tree, "Open file"), Some(false), "{name}");
        assert_eq!(usable(&tree, "Save file…"), Some(true), "{name}");
        let c = app.state(&ctx);
        let why = actions::why_not(&c, actions::get(Act::OpenAttached));
        assert_eq!(why, actions::OPENS_NOT, "{name}");
        app.act(&ctx, Act::OpenAttached);
        settle(&mut app, &ctx);
        assert!(!warned(&app) && launched().is_empty(), "{name} opened");
        app.toasts.clear();
        let p = on_page(&mut app, &ctx, id);
        double_click_at(&mut app, &ctx, p);
        assert!(!warned(&app) && launched().is_empty(), "{name} opened");
        let why = toast(&app);
        assert_eq!(why, actions::OPENS_NOT, "{name}: no reason");
        let p = on_page(&mut app, &ctx, id);
        let tree = right_click_at(&mut app, &ctx, p);
        assert!(!listed(&tree, "Open file"), "{name}: in the menu");
        assert!(listed(&tree, "Save file…"), "{name}: no Save file…");
        escape(&mut app, &ctx);
    }
}

/// An attachment that only names a file elsewhere, without holding it, is never opened or
/// saved: the inspector says so in place of Open file and Save file…, the commands are
/// greyed saying it, and a double-click on its icon says it.
#[test]
fn an_attachment_only_naming_its_file_says_it_holds_none() {
    let ctx = test_ctx();
    let scratch = Scratch::new("named");
    let (mut pdf, id) = attached("budget.xlsx", BUDGET);
    let name = Object::String(b"budget.xlsx".to_vec(), StringFormat::Literal);
    pdf.doc.get_dictionary_mut(id).unwrap().set("FS", name);
    let pdf = Pdf::from_bytes(&pdf.to_bytes().unwrap(), None).unwrap();
    let list = pdf.annotations();
    let file = list[0].file.as_ref().expect("no file named");
    assert_eq!((file.name.as_str(), file.embedded), ("budget.xlsx", false));
    let id = list[0].id;
    let mut app = app_of(&ctx, pdf, &scratch);
    launched();
    select(&mut app, &ctx, id);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(usable(&tree, "Open file"), None);
    assert_eq!(usable(&tree, "Save file…"), None);
    let noted = (tree.nodes.iter()).any(|(_, n)| n.value() == Some(actions::NOT_HELD));
    assert!(noted, "the inspector doesn't say it");
    let c = app.state(&ctx);
    for act in [Act::OpenAttached, Act::SaveAttached] {
        let why = actions::why_not(&c, actions::get(act));
        assert_eq!(why, actions::NOT_HELD, "{act:?}");
    }
    let p = on_page(&mut app, &ctx, id);
    double_click_at(&mut app, &ctx, p);
    assert!(!warned(&app) && launched().is_empty(), "opened");
    let why = toast(&app);
    assert_eq!(why, actions::NOT_HELD, "a double-click didn't say why");
}

/// An attached PDF opens in a LimarePDF tab of its own, named as the file, with no file on
/// disk (Save asks where), and no warning: LimarePDF opens PDFs itself.
#[test]
fn an_attached_pdf_opens_in_a_tab_of_its_own_without_a_warning() {
    let ctx = test_ctx();
    let scratch = Scratch::new("pdf");
    let inner = blank(2).to_bytes().unwrap();
    let (pdf, id) = attached("inner.pdf", &inner);
    let mut app = app_of(&ctx, pdf, &scratch);
    launched();
    select(&mut app, &ctx, id);
    click_in(&mut app, &ctx, "Open file");
    assert!(!warned(&app), "warned for a PDF");
    assert_eq!(app.tabs.len(), 2);
    let t = &app.tabs[app.active];
    assert_eq!((t.name(), t.path.is_none()), ("inner.pdf".into(), true));
    assert_eq!(t.page_count(), 2);
    assert!(launched().is_empty());
}

/// A double-click on the icon opens the file (Acrobat's), and the page's right-click menu
/// and the card's have Open file and Save file…; the card names the file.
#[test]
fn a_double_click_and_the_menus_open_the_file() {
    let ctx = test_ctx();
    let scratch = Scratch::new("double");
    let (pdf, id) = attached("budget.xlsx", BUDGET);
    let mut app = app_of(&ctx, pdf, &scratch);
    let p = on_page(&mut app, &ctx, id);
    double_click_at(&mut app, &ctx, p);
    assert!(warned(&app), "a double-click didn't open it");
    click_named(&mut app, &ctx, "Cancel");
    settle(&mut app, &ctx);
    let p = on_page(&mut app, &ctx, id);
    let tree = right_click_at(&mut app, &ctx, p);
    assert!(listed(&tree, "Open file"), "not in the page's menu");
    assert!(listed(&tree, "Save file…"), "not in the page's menu");
    click_item(&mut app, &ctx, "Open file");
    assert!(warned(&app), "the page's menu didn't open it");
    click_named(&mut app, &ctx, "Cancel");
    settle(&mut app, &ctx);
    // The card: its description, the file's name, and the same two in its menu.
    let ty = Typist::new(&ctx);
    let (mut pdf, id) = attached("budget.xlsx", BUDGET);
    (pdf.set_annotation(id, Some(BLUE), 1.0, "The walrus budget")).unwrap();
    let mut app = comments_tab(&ty, pdf);
    app.opened = Opened::in_folder(scratch.0.join("temp"));
    let tree = calm(&mut app, &ty);
    let c = card(&tree, "The walrus budget").expect("no card");
    assert!(c.name.contains("budget.xlsx"), "the file isn't named");
    let tree = right_click(&mut app, &ty, c.spot());
    assert_eq!(named(&tree, "Save file…"), 1, "no Save file… on the card");
    assert_eq!(named(&tree, "Open file"), 1, "no Open file on the card");
    let open = middle(&tree, "Open file");
    tap(&mut app, &ty, open);
    assert!(warned(&app), "the card's menu didn't open it");
}

/// The run's folder for opened files goes when LimarePDF closes.
#[test]
fn the_runs_folder_goes_when_limarepdf_closes() {
    let ctx = test_ctx();
    let scratch = Scratch::new("close");
    let (pdf, id) = attached("budget.xlsx", BUDGET);
    let mut app = app_of(&ctx, pdf, &scratch);
    select(&mut app, &ctx, id);
    click_in(&mut app, &ctx, "Open file");
    click_named(&mut app, &ctx, "Open");
    settle(&mut app, &ctx);
    launched();
    let folder = app.opened.folder().expect("the run's folder").to_path_buf();
    assert!(folder.exists());
    eframe::App::on_exit(&mut app);
    assert!(!folder.exists(), "left at close");
}
