use super::*;

/// Shows a pages box holding `text` for one frame, given `events`; returns where it is.
fn frame(ctx: &Context, text: &mut String, events: Vec<egui::Event>) -> egui::Rect {
    let raw = egui::RawInput {
        screen_rect: Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(400.0, 200.0),
        )),
        events,
        ..Default::default()
    };
    let mut rect = egui::Rect::NOTHING;
    let mut out = ctx.run_ui(raw, |ui| rect = pages_box(ui, text, None).rect);
    out.textures_delta.clear();
    rect
}

/// Clicks in the middle of a pages box holding `text`, then types `typed`.
fn click_and_type(text: &str, typed: &str) -> String {
    let ctx = Context::default();
    let mut text = text.to_string();
    let at = frame(&ctx, &mut text, vec![]).center();
    let click = |pressed| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    frame(
        &ctx,
        &mut text,
        vec![egui::Event::PointerMoved(at), click(true)],
    );
    frame(&ctx, &mut text, vec![click(false)]);
    frame(&ctx, &mut text, vec![]);
    frame(&ctx, &mut text, vec![egui::Event::Text(typed.into())]);
    text
}

/// The completion action comes first, Cancel last, except on macOS, where it is the
/// other way round.
#[test]
fn buttons_follow_the_platform_order() {
    let buttons = [
        Btn::danger("Replace"),
        Btn::plain("Save as…"),
        Btn::cancel(),
    ];
    let order = ordered(&buttons);
    if cfg!(target_os = "macos") {
        assert_eq!(order, [2, 1, 0]);
    } else {
        assert_eq!(order, [0, 1, 2]);
    }
}

#[test]
fn typing_into_a_pages_box_saying_all_replaces_it() {
    assert_eq!(click_and_type("all", "2-4"), "2-4");
}

#[test]
fn other_page_ranges_are_edited_where_clicked() {
    // The click lands past the end of the text, so typing adds to it.
    assert_eq!(click_and_type("1-3", ",5"), "1-3,5");
}

/// The Print dialog on a screen `size` points big, at `scale` pixels per point.
struct PrintWin {
    ctx: Context,
    s: Print,
    size: egui::Vec2,
    scale: f32,
    /// What the last frame returned.
    out: Outcome,
}

impl PrintWin {
    fn new(size: (f32, f32), scale: f32) -> Self {
        let ctx = Context::default();
        ctx.enable_accesskit();
        theme::install(&ctx);
        let printers = vec![
            Printer {
                name: "Office laser".into(),
                default: true,
            },
            Printer {
                name: "Hall inkjet".into(),
                default: false,
            },
        ];
        PrintWin {
            ctx,
            s: Print::with_papers(printers, "walrus.pdf".into()),
            size: size.into(),
            scale,
            out: Outcome::Open,
        }
    }

    /// Draws the dialog with `events`, and returns its AccessKit tree.
    fn frame(&mut self, events: Vec<egui::Event>) -> egui::accesskit::TreeUpdate {
        let mut raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(self.scale);
        let PrintWin { ctx, s, out, .. } = self;
        let mut o = ctx.run_ui(raw, |_| *out = print(ctx, s));
        o.textures_delta.clear();
        o.platform_output.accesskit_update.expect("the dialog")
    }

    fn settled(&mut self) -> egui::accesskit::TreeUpdate {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    /// Clicks the control named `label`; returns the tree once settled.
    fn click(&mut self, label: &str) -> egui::accesskit::TreeUpdate {
        let tree = self.settled();
        let p = named(&tree, label).expect(label).center();
        let press = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        self.frame(vec![egui::Event::PointerMoved(p), press(true)]);
        self.frame(vec![press(false)]);
        self.settled()
    }

    fn window(&self) -> egui::Rect {
        let id = egui::Id::unique(("dialog", "Print"));
        self.ctx.memory(|m| m.area_rect(id)).expect("the window")
    }
}

fn rect(b: egui::accesskit::Rect) -> egui::Rect {
    egui::Rect::from_min_max(
        egui::pos2(b.x0 as f32, b.y0 as f32),
        egui::pos2(b.x1 as f32, b.y1 as f32),
    )
}

/// Where the control named `label` is, if shown.
fn named(tree: &egui::accesskit::TreeUpdate, label: &str) -> Option<egui::Rect> {
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.label() == Some(label))?;
    n.bounds().map(rect)
}

/// Where the text `value` is, if shown.
fn text(tree: &egui::accesskit::TreeUpdate, value: &str) -> Option<egui::Rect> {
    let (_, n) = tree.nodes.iter().find(|(_, n)| n.value() == Some(value))?;
    n.bounds().map(rect)
}

/// Whether the control named `label` has the keyboard.
fn focused(tree: &egui::accesskit::TreeUpdate, label: &str) -> bool {
    tree.nodes
        .iter()
        .any(|(id, n)| n.label() == Some(label) && *id == tree.focus)
}

/// V01/V02: Print as in the dialog mockup, wide, at half width and at 400 points, at
/// each scale: All pages and Page range on one row, the pages to print below them only
/// once Page range is chosen (taking the keyboard, and keeping what was typed), Copies
/// beside Print on unless the window is too narrow, and the dialogs' insets and button
/// height.
#[test]
fn print_follows_the_mockup_at_every_size() {
    for size in [(1200.0, 800.0), (800.0, 800.0), (400.0, 800.0)] {
        for scale in [1.0, 1.5, 2.0] {
            let at = format!("{size:?} at {scale}");
            let mut w = PrintWin::new(size, scale);
            let tree = w.settled();
            let get = |label: &str| named(&tree, label).expect(label);
            let (all, range) = (get("All pages"), get("Page range"));
            assert!((all.center().y - range.center().y).abs() < 1.0, "{at}");
            assert!(range.left() > all.right(), "{at}");
            assert!(named(&tree, "Pages to print").is_none(), "{at}");
            let (copies, sides) = (get("Copies"), get("Print on"));
            if size.0 >= 800.0 {
                assert!((copies.top() - sides.top()).abs() < 1.0, "{at}");
                assert!(sides.left() > copies.right(), "{at}");
            } else {
                assert!(sides.top() > copies.bottom(), "{at}");
            }
            // The insets and the footer's buttons.
            let window = w.window();
            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
            assert!(screen.expand(0.5).contains_rect(window), "{at}: {window:?}");
            // Inside the window's outline.
            let edge = w.ctx.global_style().visuals.window_stroke.width;
            let side = edge + if size.0 < NARROW { 16.0 } else { SIDE };
            let title = text(&tree, "Print").expect("the title");
            assert!(
                (title.left() - window.left() - side).abs() < 1.0,
                "{at}: {title:?} in {window:?}"
            );
            assert!((get("Printer").left() - window.left() - side).abs() < 1.0);
            let cancel = get("Cancel");
            assert!(cancel.height() >= theme::DIALOG_CONTROL - 0.5, "{at}");
            assert!(window.contains_rect(cancel), "{at}");

            let tree = w.click("Page range");
            assert!(!w.s.all, "{at}");
            let field = named(&tree, "Pages to print").expect("the pages to print");
            let row = named(&tree, "Page range").unwrap();
            assert!(field.top() > row.bottom(), "{at}");
            assert!(
                field.bottom() < named(&tree, "Copies").unwrap().top(),
                "{at}"
            );
            assert!(focused(&tree, "Pages to print"), "{at}");
            assert!(field.height() >= theme::DIALOG_CONTROL - 0.5, "{at}");
            w.frame(vec![egui::Event::Text("2-3".into())]);
            assert_eq!(w.s.pages, "2-3", "{at}");

            let tree = w.click("All pages");
            assert!(w.s.all && named(&tree, "Pages to print").is_none(), "{at}");
            let tree = w.click("Page range");
            assert!(text(&tree, "2-3").is_some(), "{at}: typing lost");
            assert_eq!(w.s.range(), "2-3");
            let enter = egui::Event::Key {
                key: Key::Enter,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Default::default(),
            };
            w.frame(vec![enter]);
            assert!(w.out == Outcome::Apply, "{at}: Enter didn't print");
        }
    }
}

/// Print fits a short screen, its buttons in view, with the pages to print shown.
#[test]
fn print_fits_a_short_screen() {
    for size in [(1200.0, 300.0), (400.0, 300.0)] {
        let mut w = PrintWin::new(size, 1.0);
        w.s.all = false;
        w.s.pages = "1-3".into();
        let tree = w.settled();
        let window = w.window();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
        assert!(
            screen.expand(0.5).contains_rect(window),
            "{size:?}: {window:?}"
        );
        for b in ["Print", "Cancel"] {
            let r = named(&tree, b).expect(b);
            assert!(window.contains_rect(r), "{size:?}: {b} {r:?}");
        }
    }
}

/// Print on is a list, as in the mockup, and picking from it sets the sides.
#[test]
fn print_on_is_picked_from_a_list() {
    let mut w = PrintWin::new((1200.0, 800.0), 1.0);
    w.click("Print on");
    w.click("Both sides, flip on long edge");
    assert_eq!(w.s.sides, Sides::LongEdge);
    let tree = w.settled();
    assert!(named(&tree, "Both sides, flip on short edge").is_none());
}

/// ENH-14: Page setup under Copies and sides, its fields labelled above them: the
/// printer's paper sizes with Orientation beside them, a 400-point window too (narrower,
/// one under the other, as `columns` does); Scale in its own section, under its title. Picking from the lists sets
/// them, and Custom shows its percentage beside Scale. The preview is beside the settings
/// in a wide window and under them in a narrow one, the sheet's number under it.
#[test]
fn page_setup_and_the_preview_follow_the_mockup() {
    for size in [(1200.0, 800.0), (400.0, 800.0)] {
        let at = format!("{size:?}");
        let mut w = PrintWin::new(size, 1.0);
        w.s.folds.scale = true;
        let tree = w.settled();
        let get = |label: &str| named(&tree, label).expect(label);
        for f in ["Paper size", "Orientation"] {
            label_above(&tree, f).unwrap();
        }
        assert!(get("Paper size").top() > get("Print on").bottom(), "{at}");
        let (paper, o, scale) = (get("Paper size"), get("Orientation"), get("Scale"));
        // Beside each other, as wide as Print on's row, even in a narrow window.
        let beside = (paper.top() - o.top()).abs() < 1.0 && o.left() > paper.right();
        assert!(beside, "{at}: {paper:?} {o:?}");
        assert!(
            (o.right() - get("Print on").right()).abs() < 1.0,
            "{at}: {o:?}"
        );
        assert!(w.window().contains_rect(o), "{at}: {o:?}");
        let title = get("Scale: Shrink oversized pages");
        assert!(title.top() > o.bottom(), "{at}");
        assert!(scale.top() > title.bottom(), "{at}: {o:?} {scale:?}");
        assert!(named(&tree, "Scale percentage").is_none(), "{at}");
        let prev = get("Previous sheet");
        assert!(text(&tree, "1 of 1").is_some(), "{at}: the sheet's number");
        if size.0 >= 800.0 {
            let window = w.window();
            assert!(window.contains_rect(prev), "{at}: {prev:?} in {window:?}");
            assert!(prev.left() > get("Printer").right(), "{at}: not beside");
        } else {
            // Under the settings, scrolled to.
            assert!(prev.top() > get("Scale").bottom(), "{at}: not under");
        }
        w.click("Paper size");
        w.click("A4 (210 × 297 mm)");
        assert_eq!(w.s.paper, 1, "{at}");
        assert_eq!(w.s.setup().unwrap().paper.id, "iso_a4_210x297mm");
        w.click("Orientation");
        w.click("Landscape");
        assert_eq!(w.s.orientation, Orientation::Landscape, "{at}");
        w.click("Scale");
        let tree = w.click("Custom");
        assert_eq!(w.s.scale, Scale::Custom(100), "{at}");
        let scale = named(&tree, "Scale").unwrap();
        let n = named(&tree, "Scale percentage").expect("the percentage");
        let window = w.window();
        assert!((scale.center().y - n.center().y).abs() < 1.0, "{at}");
        let fits = n.left() > scale.right() && window.contains_rect(n);
        assert!(fits, "{at}: {scale:?} {n:?} in {window:?}");
        w.s.percent = 40;
        w.settled();
        assert_eq!(w.s.scale, Scale::Custom(40), "{at}");
    }
}

/// NEW-05: Layout's section under Scale's: Pages per sheet beside Page order where they
/// fit, one under the other otherwise, Borders around pages under them; the order and the
/// borders greyed with one page a sheet, Scale greyed with more; picking sets the page
/// setup.
#[test]
fn layout_puts_several_pages_on_a_sheet() {
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(name))
            .expect(name);
        n.is_disabled()
    };
    for size in [(1200.0, 1200.0), (400.0, 1200.0)] {
        let at = format!("{size:?}");
        let mut w = PrintWin::new(size, 1.0);
        w.s.folds.scale = true;
        w.s.folds.layout = true;
        let tree = w.settled();
        let get = |label: &str| named(&tree, label).expect(label);
        for f in ["Pages per sheet", "Page order"] {
            label_above(&tree, f).unwrap();
        }
        let (count, order) = (get("Pages per sheet"), get("Page order"));
        assert!(count.top() > get("Scale").bottom(), "{at}");
        let beside = (count.top() - order.top()).abs() < 1.0 && order.left() > count.right();
        if size.0 >= 800.0 {
            assert!(beside, "{at}: {count:?} {order:?}");
        } else {
            assert!(order.top() > count.bottom(), "{at}: {count:?} {order:?}");
        }
        let borders = get("Borders around pages");
        assert!(borders.top() > order.bottom(), "{at}");
        assert!(w.window().contains_rect(borders), "{at}");
        assert!(greyed(&tree, "Page order") && greyed(&tree, "Borders around pages"));
        assert!(!greyed(&tree, "Scale"), "{at}");
        assert!(unclear_names(&tree).is_empty(), "{at}");
        w.click("Pages per sheet");
        let tree = w.click("4");
        assert_eq!(w.s.per_sheet.pages, 4, "{at}");
        assert!(!greyed(&tree, "Page order") && !greyed(&tree, "Borders around pages"));
        assert!(greyed(&tree, "Scale"), "{at}: Scale isn't greyed");
        w.click("Page order");
        w.click("Top to bottom, right to left");
        w.click("Borders around pages");
        let per = w.s.setup().unwrap().per_sheet;
        assert_eq!(per.order, PageOrder::DownFromRight, "{at}");
        assert!(per.borders && per.pages == 4, "{at}");
        // The preview counts the sheets: one, of the document's one page.
        let tree = w.settled();
        assert!(text(&tree, "1 of 1").is_some(), "{at}");
    }
}

/// NEW-05: Print as a booklet at the top of Layout. Ticked, Pages per sheet is greyed
/// with Binding beside it in Page order's place where they fit, Sides to print under
/// them; Borders, Orientation and Scale are greyed, and Print on greyed showing the
/// booklet's sides, the choice made there kept for when it is unticked. The preview
/// counts the sides printed.
#[test]
fn layout_prints_a_booklet() {
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(name))
            .expect(name);
        n.is_disabled()
    };
    for size in [(1200.0, 1200.0), (400.0, 1200.0)] {
        let at = format!("{size:?}");
        let mut w = PrintWin::new(size, 1.0);
        w.s.folds.scale = true;
        w.s.folds.layout = true;
        w.click("Print on");
        w.click("Both sides, flip on long edge");
        let tree = w.settled();
        assert!(named(&tree, "Binding").is_none(), "{at}");
        assert!(named(&tree, "Sides to print").is_none(), "{at}");
        let tree = w.click("Print as a booklet");
        assert!(w.s.booklet, "{at}");
        let get = |label: &str| named(&tree, label).expect(label);
        for f in ["Pages per sheet", "Binding", "Sides to print"] {
            label_above(&tree, f).unwrap();
        }
        assert!(named(&tree, "Page order").is_none(), "{at}");
        let (count, binding) = (get("Pages per sheet"), get("Binding"));
        assert!(count.top() > get("Print as a booklet").bottom(), "{at}");
        let beside = (count.top() - binding.top()).abs() < 1.0 && binding.left() > count.right();
        if size.0 >= 800.0 {
            assert!(beside, "{at}: {count:?} {binding:?}");
        } else {
            assert!(
                binding.top() > count.bottom(),
                "{at}: {count:?} {binding:?}"
            );
        }
        let sides = get("Sides to print");
        assert!(sides.top() > binding.bottom(), "{at}");
        assert!(get("Borders around pages").top() > sides.bottom(), "{at}");
        assert!(w.window().contains_rect(sides), "{at}");
        for name in [
            "Pages per sheet",
            "Borders around pages",
            "Orientation",
            "Scale",
            "Print on",
        ] {
            assert!(greyed(&tree, name), "{at}: {name} isn't greyed");
        }
        assert!(!greyed(&tree, "Binding") && !greyed(&tree, "Sides to print"));
        assert!(unclear_names(&tree).is_empty(), "{at}");
        assert_eq!(w.s.sides_used(), Sides::ShortEdge, "{at}");
        w.click("Binding");
        w.click("Right");
        w.click("Sides to print");
        w.click("Back sides only");
        let b = w.s.setup().unwrap().booklet.expect("a booklet");
        assert_eq!(b.binding, Binding::Right, "{at}");
        assert_eq!(b.sides, BookletSides::Backs, "{at}");
        assert_eq!(w.s.sides_used(), Sides::One, "{at}");
        // The document's one page: the back of its one sheet, blank.
        let tree = w.settled();
        assert!(text(&tree, "1 of 1").is_some(), "{at}");
        assert!(text(&tree, "Back of sheet 1").is_some(), "{at}");
        // Unticked, Print on is as it was chosen.
        let tree = w.click("Print as a booklet");
        assert!(w.s.setup().unwrap().booklet.is_none(), "{at}");
        assert_eq!(w.s.sides_used(), Sides::LongEdge, "{at}");
        assert!(
            !greyed(&tree, "Print on") && !greyed(&tree, "Orientation"),
            "{at}"
        );
        assert!(named(&tree, "Binding").is_none(), "{at}");
    }
}

/// What is less used folds under carets, as Chrome's and Windows' print dialogs do, a
/// section each: Scale, Layout and (not on Windows) Advanced, each closed when Print
/// opens, its title saying what is chosen, the printer, pages, copies, sides, paper and
/// orientation shown. The closed dialog fits a 1366 × 768 laptop's window without
/// scrolling. Each opens from its own caret, and closes again. A setting that changes the
/// printout (remembered from last time) opens its section, which stays open, saying why;
/// set back to the usual, it can be closed again.
#[test]
fn sections_fold_what_is_less_used() {
    const SCALE: &str = "Scale: Shrink oversized pages";
    const LAYOUT: &str = "Layout: 1 page per sheet";
    // Narrow, the preview is under the settings: tall enough to click the sections.
    for size in [(1366.0, 700.0), (400.0, 1300.0)] {
        let at = format!("{size:?}");
        let mut w = PrintWin::new(size, 1.0);
        let tree = w.settled();
        for hidden in [
            "Scale",
            "Pages per sheet",
            "Print as a booklet",
            "Print as image",
        ] {
            assert!(named(&tree, hidden).is_none(), "{at}: {hidden} shown");
        }
        assert!(named(&tree, "More settings").is_none(), "{at}");
        let orientation = named(&tree, "Orientation").expect("Orientation");
        let scale = named(&tree, SCALE).expect(SCALE);
        let layout = named(&tree, LAYOUT).expect(LAYOUT);
        assert!(scale.top() > orientation.bottom(), "{at}");
        assert!(layout.top() > scale.bottom(), "{at}");
        let last = match cfg!(windows) {
            true => layout,
            false => {
                let advanced = named(&tree, "Advanced").expect("Advanced");
                assert!(advanced.top() > layout.bottom(), "{at}");
                advanced
            }
        };
        let window = w.window();
        let print = named(&tree, "Print").unwrap();
        if size.0 > 1000.0 {
            // Nothing scrolled away: the last section whole, above the buttons.
            assert!(window.contains_rect(last), "{at}: {last:?} in {window:?}");
            assert!(last.bottom() < print.top(), "{at}");
        }
        assert!(unclear_names(&tree).is_empty(), "{at}");
        // Each opens on its own: in a window tall enough for all of them open.
        w.size.y = 1300.0;
        let tree = w.click(SCALE);
        assert_eq!(
            w.s.folds,
            Folds {
                scale: true,
                ..Folds::default()
            },
            "{at}"
        );
        let list = named(&tree, "Scale").expect("Scale inside");
        assert!(list.top() > named(&tree, SCALE).unwrap().bottom(), "{at}");
        assert!(named(&tree, "Pages per sheet").is_none(), "{at}");
        let tree = w.click(LAYOUT);
        assert!(
            w.s.folds.layout && named(&tree, "Pages per sheet").is_some(),
            "{at}"
        );
        if !cfg!(windows) {
            let tree = w.click("Advanced");
            assert!(w.s.folds.advanced, "{at}");
            assert!(named(&tree, "Print as image").is_some(), "{at}");
        }
        let tree = w.settled();
        assert!(unclear_names(&tree).is_empty(), "{at}");
        // Folded at once: test frames have no clock to animate by.
        w.ctx.all_styles_mut(|s| s.animation_time = 0.0);
        let tree = w.click(SCALE);
        assert!(!w.s.folds.scale && named(&tree, "Scale").is_none(), "{at}");
        assert!(w.s.folds.layout, "{at}");
    }
    // Remembered from last time: its section open by itself, titled so, kept open.
    for (set, title, inside) in [
        (
            (|s: &mut Print| s.booklet = true) as fn(&mut Print),
            "Layout: Booklet, bound on the left",
            "Print as a booklet",
        ),
        (
            |s: &mut Print| s.per_sheet.pages = 4,
            "Layout: 4 pages per sheet",
            "Pages per sheet",
        ),
        (
            |s: &mut Print| s.scale = Scale::Fit,
            "Scale: Fit to printable area",
            "Scale",
        ),
        (
            // As the app opens Print with a custom scale remembered.
            |s: &mut Print| (s.scale, s.percent) = (Scale::Custom(65), 65),
            "Scale: Custom, 65%",
            "Scale percentage",
        ),
    ] {
        let mut w = PrintWin::new((1366.0, 900.0), 1.0);
        set(&mut w.s);
        let tree = w.settled();
        assert!(named(&tree, inside).is_some(), "{title}");
        let tree = w.click(title);
        assert!(named(&tree, inside).is_some(), "{title}: closed");
    }
    // Several a sheet: Scale's title says each page is fitted.
    let mut w = PrintWin::new((1366.0, 900.0), 1.0);
    w.s.per_sheet.pages = 2;
    let tree = w.settled();
    assert!(named(&tree, "Scale: Each page fitted to its place").is_some());
    // A booklet unticked: Layout can be closed again.
    let mut w = PrintWin::new((1366.0, 900.0), 1.0);
    w.ctx.all_styles_mut(|s| s.animation_time = 0.0);
    w.s.booklet = true;
    w.s.binding = Binding::Right;
    w.s.booklet_sides = BookletSides::Fronts;
    let tree = w.settled();
    let title = "Layout: Booklet, bound on the right, front sides only";
    assert!(named(&tree, title).is_some());
    w.click("Print as a booklet");
    assert!(!w.s.booklet && w.s.folds.layout);
    let tree = w.click(LAYOUT);
    assert!(!w.s.folds.layout && named(&tree, "Pages per sheet").is_none());
}

/// Printing selected text, its layout is chosen in a group of its own, Selected text, in
/// Pages' place and shown with the sections closed, apart from Layout's pages per sheet
/// and booklets.
#[test]
fn printing_a_selection_chooses_its_layout_in_its_own_group() {
    let mut w = PrintWin::new((1200.0, 1200.0), 1.0);
    w.s.selection = Some(Layout::Original);
    let tree = w.settled();
    let plain = named(&tree, Layout::Plain.label()).expect("the layouts");
    assert!(named(&tree, "All pages").is_none());
    assert!(plain.bottom() < named(&tree, "Copies").unwrap().top());
    let tree = w.click("Layout: 1 page per sheet");
    let count = named(&tree, "Pages per sheet").unwrap();
    assert!(count.top() > plain.bottom());
    // Shown as often as another group's title.
    let shown = |title: &str| {
        let titles = tree.nodes.iter().filter(|(_, n)| n.value() == Some(title));
        titles.count()
    };
    assert_eq!(shown("Selected text"), shown("Page setup"));
}

/// ENH-14: Print waits for the printer's paper sizes, greyed and saying so, Enter in the
/// page range doing nothing meanwhile; sizes that can't be found are said, with Try
/// again.
#[test]
fn print_waits_for_the_paper_sizes() {
    let mut w = PrintWin::new((1200.0, 800.0), 1.0);
    w.s.papers = Papers::Asking(7, "Office laser".into());
    let tree = w.settled();
    assert!(text(&tree, "Finding the printer's paper sizes…").is_some());
    let greyed = |tree: &egui::accesskit::TreeUpdate, name: &str| {
        let (_, n) = (tree.nodes.iter())
            .find(|(_, n)| n.label() == Some(name))
            .expect(name);
        n.is_disabled()
    };
    assert!(greyed(&tree, "Print"), "Print isn't greyed");
    assert!(named(&tree, "Paper size").is_none());
    w.click("Page range");
    let enter = egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::Text("1".into())]);
    w.frame(vec![enter]);
    assert!(w.out == Outcome::Open, "Enter printed without a paper");
    let why = "the printing service didn't answer within 10 seconds";
    w.s.papers_found(7, Err(why.into()), None);
    let tree = w.settled();
    let said = format!("LimarePDF couldn't find the paper sizes this printer takes: {why}.");
    assert!(text(&tree, &said).is_some(), "the reason isn't said");
    assert!(!greyed(&tree, "Try again"));
    let p = named(&tree, "Try again").unwrap().center();
    let press = |pressed| egui::Event::PointerButton {
        pos: p,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Default::default(),
    };
    w.frame(vec![egui::Event::PointerMoved(p), press(true)]);
    w.frame(vec![press(false)]);
    assert!(w.out == Outcome::Apply, "Try again did nothing");
}

/// ENH-14: the paper sizes asked for are the chosen printer's; an earlier search's come
/// too late and are left out; the paper last used with the printer is chosen, else its
/// default.
#[test]
fn the_paper_sizes_are_the_chosen_printers() {
    let printers = vec![
        Printer {
            name: "Office laser".into(),
            default: true,
        },
        Printer {
            name: "Hall inkjet".into(),
            default: false,
        },
    ];
    let mut s = Print::with_papers(printers, "walrus.pdf".into());
    let list = match &s.papers {
        Papers::Found(_, list) => list.clone(),
        p => panic!("{p:?}"),
    };
    assert_eq!(s.papers_wanted(), None);
    s.printer = 1;
    assert_eq!(s.papers_wanted().as_deref(), Some("Hall inkjet"));
    assert!(s.setup().is_none(), "the other printer's paper");
    s.papers = Papers::Asking(3, "Hall inkjet".into());
    assert_eq!(s.papers_wanted(), None);
    s.papers_found(2, Ok(PaperList::default()), None);
    assert_eq!(s.papers, Papers::Asking(3, "Hall inkjet".into()));
    s.papers_found(3, Ok(list.clone()), Some("iso_a4_210x297mm"));
    assert_eq!(s.setup().unwrap().paper.id, "iso_a4_210x297mm");
    // A paper the printer no longer takes: its default.
    s.papers = Papers::Asking(4, "Hall inkjet".into());
    s.papers_found(4, Ok(list), Some("na_legal_8.5x14in"));
    assert_eq!(s.setup().unwrap().paper.id, "na_letter_8.5x11in");
    // Not ready while the printers are looked for.
    let s = Print::looking(9, "walrus.pdf".into());
    assert_eq!(s.papers_wanted(), None);
}

/// BUG-50: a dialog keeps its top as its content grows (Page range's field shown,
/// Layout opened), extending downward as desktop dialogs do; it moved up by half of what
/// was added, kept centred.
#[test]
fn print_keeps_its_top_as_it_grows() {
    // Tall enough for it all, Layout open too.
    let mut w = PrintWin::new((1200.0, 1600.0), 1.0);
    w.settled();
    let before = w.window();
    w.click("Page range");
    let ranged = w.window();
    assert!(ranged.height() > before.height() + 10.0, "{ranged:?}");
    let kept = |r: egui::Rect| (r.top() - before.top()).abs() < 0.5;
    assert!(kept(ranged), "{before:?} to {ranged:?}");
    w.click("Layout: 1 page per sheet");
    for _ in 0..10 {
        w.frame(vec![]);
    }
    let open = w.window();
    assert!(open.height() > ranged.height() + 10.0, "{open:?}");
    assert!(kept(open), "{before:?} to {open:?}");
}

/// ENH-48: Copies is a spin box: a number out of range typed in becomes the nearest
/// allowed, and a note under it, in the dialog, says so; ▲ steps it.
#[test]
fn copies_out_of_range_uses_the_nearest_and_says_so() {
    let mut w = PrintWin::new((1200.0, 800.0), 1.0);
    w.click("Copies");
    w.frame(vec![egui::Event::Text("0".into())]);
    let enter = egui::Event::Key {
        key: Key::Enter,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    };
    w.frame(vec![enter]);
    let tree = w.settled();
    assert_eq!(w.s.copies, 1);
    let said = "Copies can be 1 to 999, so 1 was used.";
    let note = text(&tree, said).expect("the note");
    let copies = named(&tree, "Copies").unwrap();
    assert!(note.top() >= copies.bottom(), "{note:?} under {copies:?}");
    let window = w.window();
    assert!(window.contains_rect(note), "{note:?} outside {window:?}");
    let tree = w.click("Increase Copies");
    assert_eq!(w.s.copies, 2);
    assert!(named(&tree, "Decrease Copies").is_some());
}

/// ENH-47: printers found choose the one last printed to when it is listed, else the
/// default; a fuller list keeps the printer chosen; a list that can't be had is said only
/// when no printers are shown.
#[test]
fn the_printer_chosen_is_kept_as_more_are_found() {
    let p = |name: &str, default| Printer {
        name: name.into(),
        default,
    };
    let mut s = Print::looking(3, "walrus.pdf".into());
    s.found(Ok(vec![p("Office", true)]), Some("Hall"));
    assert!(s.ready());
    assert_eq!(s.printers[s.printer].name, "Office");
    let more = vec![p("Office", true), p("Attic", false), p("Hall", false)];
    s.found(Ok(more.clone()), Some("Hall"));
    assert_eq!(s.printers[s.printer].name, "Office", "the choice changed");
    s.printer = 1;
    s.found(Ok(more.clone()), Some("Hall"));
    assert_eq!(s.printers[s.printer].name, "Attic");
    s.found(Err("lpstat: scheduler is not running".into()), None);
    assert!(s.ready() && s.printers.len() == 3, "{:?}", s.search);
    // A new search: the printer last printed to.
    let mut s = Print::looking(4, "walrus.pdf".into());
    s.found(Ok(more), Some("Hall"));
    assert_eq!(s.printers[s.printer].name, "Hall");
    let mut s = Print::looking(5, "walrus.pdf".into());
    s.found(Err("lpstat: scheduler is not running".into()), None);
    assert!(matches!(s.search, Search::Failed(_)));
    // Printers found earlier in the session: a service that no longer answers is said.
    let mut s = Print::looking(6, "walrus.pdf".into());
    s.found_earlier(vec![p("Office", true)], None, 6);
    assert!(s.ready() && s.listing == Some(6) && s.earlier);
    s.found(Err("lpstat: scheduler is not running".into()), None);
    assert!(matches!(s.search, Search::Failed(_)), "{:?}", s.search);
}

/// A long printer name keeps Print inside a narrow screen, chosen and in the open list.
#[test]
fn a_long_printer_name_fits_chosen_and_listed() {
    let long = "Upstairs_colour_inkjet_beside_the_staff_room_on_the_second_floor_near_the_lift";
    let mut w = PrintWin::new((400.0, 800.0), 1.0);
    w.s.printers[1].name = long.into();
    w.s.printer = 1;
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, w.size).expand(0.5);
    w.settled();
    assert!(screen.contains_rect(w.window()), "{:?}", w.window());
    let tree = w.click("Printer");
    let item = named(&tree, long).expect("the listed printer");
    assert!(screen.contains_rect(item), "{item:?}");
}

/// A page range that can't be printed is reported under it, above Copies.
#[test]
fn a_wrong_page_range_is_reported_under_it() {
    let mut w = PrintWin::new((1200.0, 800.0), 1.0);
    w.s.all = false;
    w.s.pages = "9".into();
    w.s.error = Some("There is no page 9.".into());
    let tree = w.settled();
    let e = text(&tree, "There is no page 9.").expect("the error");
    assert!(e.top() > named(&tree, "Pages to print").unwrap().bottom());
    assert!(e.bottom() < named(&tree, "Copies").unwrap().top());
}

/// G02: a dialog drawn on a tall screen fits again when the screen gets shorter (its
/// footer once kept it as tall as it had been), with its buttons on screen and a footer
/// note that wraps kept beside them, inside the window.
#[test]
fn a_dialog_fits_again_when_the_screen_gets_shorter() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let offers: Vec<Offer> = (1..=4)
        .map(|i| Offer {
            title: Some(format!("Report {i}.pdf")),
            detail: "From /home/sam/Documents, 3 pages, kept until 1 December".into(),
        })
        .collect();
    let id = egui::Id::unique(("dialog", "Recover unsaved changes"));
    for size in [
        (400.0, 800.0),
        (400.0, 300.0),
        (1000.0, 800.0),
        (700.0, 300.0),
    ] {
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size.into());
        let mut tree = None;
        for _ in 0..5 {
            let raw = egui::RawInput {
                screen_rect: Some(screen),
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |_| {
                restore(&ctx, &offers);
            });
            out.textures_delta.clear();
            tree = out.platform_output.accesskit_update;
        }
        let tree = tree.expect("the dialog's widgets");
        let at = |label: &str| {
            let node = tree
                .nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) || n.value() == Some(label));
            let b = node.and_then(|(_, n)| n.bounds()).expect(label);
            egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            )
        };
        let window = ctx.memory(|m| m.area_rect(id)).expect("the window");
        let not_now = at("Not now");
        let note = at("Not now keeps the copies until the date shown.");
        let screen = screen.expand(0.5);
        assert!(screen.contains_rect(window), "{size:?}: window {window:?}");
        assert!(window.contains_rect(not_now), "{size:?}: {not_now:?}");
        assert!(window.contains_rect(note), "{size:?}: note {note:?}");
        let beside = note.y_range().intersects(not_now.y_range());
        assert!(beside, "{size:?}: {note:?}, {not_now:?}");
    }
}

/// Batch 7b: Password required and Your name for comments label their fields above
/// them, as Print does, wide and narrow.
#[test]
fn password_and_name_have_labels_above_their_fields() {
    for size in [egui::vec2(1200.0, 800.0), egui::vec2(400.0, 800.0)] {
        let mut s = Password {
            path: PathBuf::from("walrus.pdf"),
            input: String::new(),
            error: Some("That isn't the password.".into()),
        };
        let tree = drawn(size, |ctx| {
            password(ctx, &mut s, false);
        });
        label_above(&tree, "Password").unwrap();
        let field = named(&tree, "Password").unwrap();
        let e = text(&tree, "That isn't the password.").expect("the error");
        assert!(e.top() >= field.bottom(), "{size:?}: not under it");
        let mut name = "Sam".to_string();
        let tree = drawn(size, |ctx| {
            comment_name(ctx, &mut name);
        });
        label_above(&tree, "Name").unwrap();
    }
}

/// Batch 7b: Remove hidden information in two headed groups, what is ticked at first
/// and what isn't, each heading above its kinds.
#[test]
fn hidden_information_is_in_two_groups() {
    use limarepdf_core::Hidden;
    let mut s = RemoveHidden {
        kinds: Hidden::ALL
            .iter()
            .map(|&h| (h, 1, (h as usize) < Hidden::Comments as usize))
            .collect(),
    };
    let tree = drawn(egui::vec2(1200.0, 800.0), |ctx| {
        remove_hidden(ctx, Some("walrus.pdf"), &mut s);
    });
    let kind = |h: Hidden| {
        let name = format!("{} (1 found)", h.label());
        named(&tree, &name).unwrap_or_else(|| panic!("no {name}"))
    };
    let removed = text(&tree, "Removed by default").expect("the first heading");
    let kept = text(&tree, "Kept by default").expect("the second heading");
    assert!(removed.bottom() <= kind(Hidden::Metadata).top());
    assert!(kind(Hidden::PrivateData).bottom() <= kept.top());
    assert!(kept.bottom() <= kind(Hidden::Comments).top());
}

/// PB-08: a kind the document has none of is greyed out and unticked, though chosen; one
/// it has shows the choice.
#[test]
fn hidden_kinds_the_document_lacks_are_unticked() {
    use egui::accesskit::Toggled;
    use limarepdf_core::Hidden;
    let mut s = RemoveHidden {
        kinds: vec![(Hidden::Metadata, 0, true), (Hidden::Scripts, 2, true)],
    };
    let tree = drawn(egui::vec2(1200.0, 800.0), |ctx| {
        remove_hidden(ctx, None, &mut s);
    });
    let node = |name: String| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(&name));
        n.map(|(_, n)| (n.toggled(), n.is_disabled()))
    };
    let none = node(format!("{} (none)", Hidden::Metadata.label()));
    assert_eq!(none, Some((Some(Toggled::False), true)));
    let found = node(format!("{} (2 found)", Hidden::Scripts.label()));
    assert_eq!(found, Some((Some(Toggled::True), false)));
    assert!(s.kinds[0].2, "the choice is kept");
}

/// Batch 7b: recovered documents are rows of one list, each with its buttons beside
/// it, or under it when the window is narrow.
#[test]
fn recovered_documents_are_rows_with_their_buttons() {
    let offers = [Offer {
        title: Some("Report.pdf".into()),
        detail: "From /home/sam/Documents, 3 pages".into(),
    }];
    for (width, beside) in [(1000.0, true), (400.0, false)] {
        let tree = drawn(egui::vec2(width, 800.0), |ctx| {
            restore(ctx, &offers);
        });
        let title = text(&tree, "Report.pdf").expect("the title");
        let detail = text(&tree, "From /home/sam/Documents, 3 pages").unwrap();
        let restore = named(&tree, "Restore Report.pdf");
        let discard = named(&tree, "Discard Report.pdf");
        let (restore, discard) = (restore.unwrap(), discard.unwrap());
        if beside {
            let text = title.right().max(detail.right());
            assert!(restore.left() > text, "{width}");
            assert!(restore.y_range().intersects(title.y_range()), "{width}");
        } else {
            assert!(restore.top() >= detail.bottom(), "{width}");
        }
        assert!(discard.left() > restore.right(), "{width}: Tab order");
    }
}

/// G08: Recover unsaved changes, with several documents and a copy that can't be
/// restored, wide, narrow and short: each row's buttons say which document they act on,
/// every control is clearly named, the window and Not now are on screen, and Esc keeps
/// the copies (Not now).
#[test]
fn each_recovered_document_s_buttons_say_which_it_is() {
    let offers = [
        Offer {
            title: Some("Report.pdf".into()),
            detail: "From /home/sam/Documents, 3 pages".into(),
        },
        Offer {
            title: Some("Minutes.pdf".into()),
            detail: "From /home/sam/Documents, 1 page".into(),
        },
        Offer {
            title: None,
            detail: "It can't be restored: its file is damaged.".into(),
        },
    ];
    for size in [
        (1000.0, 800.0),
        (400.0, 800.0),
        (1000.0, 300.0),
        (400.0, 300.0),
    ] {
        let size = egui::Vec2::from(size);
        let tree = drawn(size, |ctx| {
            restore(ctx, &offers);
        });
        assert_eq!(unclear_names(&tree), [""; 0], "{size:?}");
        for name in [
            "Restore Report.pdf",
            "Discard Report.pdf",
            "Restore Minutes.pdf",
            "Discard Minutes.pdf",
            "Show the file of copy 3",
            "Discard copy 3",
        ] {
            assert!(named(&tree, name).is_some(), "{size:?}: no {name}");
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
        let not_now = named(&tree, "Not now").expect("Not now");
        assert!(screen.contains_rect(not_now), "{size:?}: {not_now:?}");

        let ctx = Context::default();
        theme::install(&ctx);
        let mut out = RestoreOut::Open;
        for events in [vec![], vec![], vec![], vec![], vec![esc()]] {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, size)),
                events,
                ..Default::default()
            };
            ctx.run_ui(raw, |_| out = restore(&ctx, &offers))
                .textures_delta
                .clear();
        }
        assert_eq!(out, RestoreOut::NotNow, "{size:?}");
    }
}

fn esc() -> egui::Event {
    egui::Event::Key {
        key: Key::Escape,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Default::default(),
    }
}

/// G08: a message's Copy puts its title and text on the clipboard, for passing on an
/// error's details, and leaves the message open; OK closes it.
#[test]
fn a_message_can_be_copied() {
    let ctx = Context::default();
    ctx.enable_accesskit();
    theme::install(&ctx);
    let (title, text) = ("Couldn't save", "The folder /home/sam can't be written to.");
    let frame = |events: Vec<egui::Event>| {
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(800.0, 600.0),
            )),
            events,
            ..Default::default()
        };
        let mut outcome = Outcome::Open;
        let mut o = ctx.run_ui(raw, |_| outcome = message(&ctx, title, text));
        o.textures_delta.clear();
        (outcome, o.platform_output)
    };
    let press = |at: egui::Pos2| {
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        };
        [
            vec![egui::Event::PointerMoved(at), button(true)],
            vec![button(false)],
        ]
    };
    for _ in 0..3 {
        frame(vec![]);
    }
    let tree = frame(vec![]).1.accesskit_update.expect("the message");
    let copy = named(&tree, "Copy").expect("Copy").center();
    let [down, up] = press(copy);
    frame(down);
    let (outcome, output) = frame(up);
    let copied = output
        .commands
        .iter()
        .any(|c| *c == egui::OutputCommand::CopyText(format!("{title}\n\n{text}")));
    assert!(copied, "{:?}", output.commands);
    assert!(outcome == Outcome::Open, "Copy closed the message");
    let tree = frame(vec![]).1.accesskit_update.expect("the message");
    let ok = named(&tree, "OK").expect("OK").center();
    let [down, up] = press(ok);
    frame(down);
    assert!(frame(up).0 == Outcome::Cancel, "OK didn't close it");
}
