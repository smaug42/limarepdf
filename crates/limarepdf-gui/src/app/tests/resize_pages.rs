//! Resize pages (#248): the Pages band's Resize and the inspector's Resize pages, which make
//! the pages a paper size in one undo step, said in a toast with Undo; and Crop's Trim white
//! margins, which crops the pages to what is drawn on them.

use super::*;
use limarepdf_core::ContentFit;

/// An app with one document of two Letter pages, its widgets named for screen readers.
fn ready(ctx: &egui::Context) -> App {
    ctx.enable_accesskit();
    theme::install(ctx);
    app_with(ctx, 1)
}

/// What the last toast says.
fn toast(app: &App) -> String {
    app.toasts.last().map_or(String::new(), |t| t.text.clone())
}

/// Whether the control named `name` is greyed.
fn greyed(tree: &egui::accesskit::TreeUpdate, name: &str) -> bool {
    let found = (tree.nodes.iter()).find(|(_, n)| n.label() == Some(name));
    found.unwrap_or_else(|| panic!("no {name}")).1.is_disabled()
}

/// How many undo steps the document in front has.
fn steps(app: &App) -> usize {
    app.tabs[0].history().1
}

/// The paper called `name`.
fn paper(name: &str) -> (f32, f32) {
    limarepdf_core::paper_size(name).unwrap()
}

/// Whether sizes `a` and `b` are the same to within a hundredth of a point.
fn same(a: (f32, f32), b: (f32, f32)) -> bool {
    (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01
}

/// The band's Resize opens Resize pages alone, the local paper offered first, and Resize 2
/// pages makes them A4, one undo step, which a toast with Undo says. Before, a page couldn't
/// be made another paper size.
#[test]
fn pages_are_resized_to_a_paper_in_one_undo_step() {
    let ctx = egui::Context::default();
    let mut app = ready(&ctx);
    app.band = Band::Pages;
    click_named(&mut app, &ctx, "Resize");
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Resize pages");
    let form = &app.tabs[0].forms.resize;
    assert_eq!(form.paper, Some(local_paper()), "not the local paper");
    assert_eq!(form.pages, "all");
    app.tabs[0].forms.resize.paper = Some(paper("A4"));
    let undo = steps(&app);
    click_named(&mut app, &ctx, "Resize 2 pages");
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    let sizes = app.tabs[0].pdf.page_sizes();
    assert!(sizes.into_iter().all(|s| same(s, paper("A4"))));
    assert_eq!(steps(&app), undo + 1, "not one undo step");
    assert_eq!(toast(&app), "Resized 2 pages to A4. Undo brings them back.");
    let undoable = app.toasts.last().is_some_and(|t| t.undo.is_some());
    assert!(undoable, "no Undo");
    app.tabs[0].undo(&ctx);
    assert_eq!(app.tabs[0].pdf.page_sizes(), [(612.0, 792.0); 2]);
    // The paper they already are: nothing changes, and that is said.
    app.tabs[0].forms.resize.paper = Some(paper("Letter"));
    click_named(&mut app, &ctx, "Resize 2 pages");
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    assert_eq!(steps(&app), undo, "an undo step for nothing");
    assert_eq!(
        toast(&app),
        "The pages are already Letter: nothing changed."
    );
}

/// Insert blank page's paper buttons give the papers of those names, as Resize pages has
/// them: a page put in as A4 is exactly A4, 210 × 297 mm. Before, its A4 was 595 × 842
/// points.
#[test]
fn a_blank_page_inserted_as_a4_is_exactly_a4() {
    let ctx = egui::Context::default();
    let mut app = ready(&ctx);
    app.tabs[0].ed.selection = Selection::pages_from([0].into());
    click_named(&mut app, &ctx, "Insert blank page");
    for name in ["Legal", "A4"] {
        click_named(&mut app, &ctx, name);
        let size = app.tabs[0].forms.blank;
        assert!(same(size, paper(name)), "{name}: {size:?}");
    }
    click_named(&mut app, &ctx, "Insert after page 1");
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    let sizes = app.tabs[0].pdf.page_sizes();
    assert_eq!(sizes.len(), 3);
    assert!(same(sizes[1], paper("A4")), "{:?}", sizes[1]);
}

/// The margins are greyed while the content keeps its size, which says what passes the
/// paper's edges; on A5, Letter pages kept at their size pass them, which the toast says.
/// With pages selected, Resize pages is among the page's properties too, and their range
/// is filled in.
#[test]
fn margins_are_greyed_while_the_content_keeps_its_size() {
    let ctx = egui::Context::default();
    let mut app = ready(&ctx);
    app.act(&ctx, Act::Resize);
    let margins = ["Top margin", "Bottom margin", "Left margin", "Right margin"];
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in margins {
        assert!(!greyed(&tree, name), "{name} greyed, scaled to fit");
    }
    app.tabs[0].forms.resize.fit = ContentFit::KeepSize;
    let tree = settled_at(&mut app, &ctx, 1400.0);
    for name in margins {
        assert!(greyed(&tree, name), "{name} not greyed, kept at its size");
    }
    let said = "What passes the paper's edges doesn't show, but stays in the file.";
    let shown = (tree.nodes.iter()).any(|(_, n)| n.value() == Some(said));
    assert!(shown, "not said");
    app.tabs[0].forms.resize.paper = Some(paper("A5"));
    // Greyed, they aren't used: these would leave no room on the paper, refused.
    app.tabs[0].forms.resize.margins = [300.0; 4];
    click_named(&mut app, &ctx, "Resize 2 pages");
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    assert!((app.tabs[0].pdf.page_sizes().into_iter()).all(|s| same(s, paper("A5"))));
    assert_eq!(
        toast(&app),
        "Resized 2 pages to A5. Undo brings them back. On pages 1, 2, the content passes \
         the paper's edges: that part doesn't show, but stays in the file."
    );
    // Page 2 selected: Resize pages under Page properties, for it.
    app.tabs[0].forms.close = app.tabs[0].forms.task;
    app.tabs[0].ed.selection = Selection::Pages([1].into());
    settled_at(&mut app, &ctx, 1400.0);
    assert_eq!(inspector::title(&app.tabs[0]), "Selected page");
    click_named(&mut app, &ctx, "Page properties");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(node(&tree, "Resize pages").is_some(), "not a page property");
    assert_eq!(app.tabs[0].forms.resize.pages, "2");
}

/// While a task runs, Resize waits, greyed; the page's right-click menu has Resize pages
/// beside Crop pages.
#[test]
fn resize_waits_for_a_task_and_is_in_the_pages_menu() {
    let ctx = egui::Context::default();
    let mut app = ready(&ctx);
    app.act(&ctx, Act::Resize);
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(!greyed(&tree, "Resize 2 pages"));
    let (go, gate) = channel();
    app.job_gate = Some(gate);
    app.act(&ctx, Act::RemoveBlank);
    assert!(app.busy, "nothing started");
    let tree = settled_at(&mut app, &ctx, 1400.0);
    assert!(greyed(&tree, "Resize 2 pages"), "usable while a task runs");
    go.send(()).unwrap();
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    let items = actions::context_items(&Selection::Pages([0].into()));
    let with_crop = (items.iter()).find(|g| g.contains(&Act::Crop)).unwrap();
    assert!(with_crop.contains(&Act::Resize), "{with_crop:?}");
}

/// Crop's Trim white margins crops a page to what is drawn on it, with a little room, one
/// undo step that a toast with Undo says, leaving a blank page as it was; the Crop form
/// shows the margins trimmed.
#[test]
fn white_margins_are_trimmed_from_crop() {
    let ctx = egui::Context::default();
    let mut app = ready(&ctx);
    let font = FontChoice::default();
    let walrus = |p: &mut Pdf| p.add_text(0, (100.0, 200.0), "Walrus", font, 40.0, [0.0; 3]);
    assert!(app.tabs[0].edit(&ctx, walrus));
    app.act(&ctx, Act::Crop);
    settled_at(&mut app, &ctx, 1400.0);
    let undo = steps(&app);
    click_named(&mut app, &ctx, "Trim white margins");
    wait_for(&mut app, &ctx, |a| a.jobs.is_empty());
    assert_eq!(
        toast(&app),
        "Trimmed the white margins of 1 page. Undo brings it back. Left page 2 as it was: \
         it is blank."
    );
    assert_eq!(steps(&app), undo + 1, "not one undo step");
    let t = &app.tabs[0];
    let m = t.pdf.crop_margins(0).unwrap();
    assert!(m.iter().all(|&v| v > 50.0), "not trimmed: {m:?}");
    assert_eq!(t.pdf.crop_margins(1).unwrap(), [0.0; 4]);
    settled_at(&mut app, &ctx, 1400.0);
    let form = app.tabs[0].forms.crop.margins;
    assert_eq!(form, m, "the form not brought up to date");
    app.tabs[0].undo(&ctx);
    assert_eq!(app.tabs[0].pdf.crop_margins(0).unwrap(), [0.0; 4]);
}
