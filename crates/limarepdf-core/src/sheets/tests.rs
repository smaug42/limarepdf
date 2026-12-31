use super::*;

/// Letter, with the margins the user's HP reports (4.23 mm, 12 points).
fn letter(margins: Option<[f32; 4]>) -> Paper {
    Paper {
        id: "na_letter_8.5x11in".into(),
        label: "Letter (8.5 × 11 in)".into(),
        size: (612.0, 792.0),
        margins,
    }
}

fn setup(paper: Paper, orientation: Orientation, scale: Scale) -> PageSetup {
    PageSetup {
        paper,
        orientation,
        scale,
        per_sheet: PerSheet::default(),
        booklet: None,
    }
}

const HP: Option<[f32; 4]> = Some([12.0; 4]);

fn close(a: [f32; 4], b: [f32; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01)
}

#[test]
fn a_small_page_prints_at_its_own_size_centred() {
    // 4 x 3 in, wider than tall: turned onto the upright sheet.
    let s = setup(letter(HP), Orientation::Automatic, Scale::ShrinkOversized);
    let p = place((288.0, 216.0), &s);
    assert!(p.turns == 1 && !p.cut);
    assert_eq!(p.scale, 1.0);
    assert!(close(p.rect, [198.0, 252.0, 414.0, 540.0]), "{p:?}");
    assert_eq!(p.sheet, (612.0, 792.0));
}

#[test]
fn a_page_the_papers_size_shrinks_to_the_printable_area() {
    let s = setup(letter(HP), Orientation::Automatic, Scale::ShrinkOversized);
    let p = place((612.0, 792.0), &s);
    assert!(p.turns == 0 && !p.cut);
    // The width limits: 588 of 612.
    assert!((p.scale - 588.0 / 612.0).abs() < 1e-5, "{p:?}");
    let h = 792.0 * 588.0 / 612.0;
    let y = (792.0 - h) / 2.0;
    assert!(close(p.rect, [12.0, y, 600.0, y + h]), "{p:?}");
}

#[test]
fn fit_enlarges_a_small_page_to_the_printable_area() {
    let s = setup(letter(HP), Orientation::Automatic, Scale::Fit);
    let p = place((288.0, 216.0), &s);
    // Turned, 216 x 288; the height limits: 768 / 288.
    assert!(p.turns == 1 && !p.cut);
    assert!((p.scale - 768.0 / 288.0).abs() < 1e-5, "{p:?}");
    assert!(close(p.rect, [18.0, 12.0, 594.0, 780.0]), "{p:?}");
}

#[test]
fn actual_size_centres_a_page_larger_than_the_paper_and_says_it_is_cut() {
    // A4 on Letter: wider and taller than the printable area.
    let s = setup(letter(HP), Orientation::Automatic, Scale::ActualSize);
    let p = place((595.28, 841.89), &s);
    assert!(p.turns == 0 && p.cut);
    assert_eq!(p.scale, 1.0);
    let (x, y) = (12.0 + (588.0 - 595.28) / 2.0, 12.0 + (768.0 - 841.89) / 2.0);
    assert!(close(p.rect, [x, y, x + 595.28, y + 841.89]), "{p:?}");
}

#[test]
fn custom_scale_goes_from_one_to_four_hundred_percent() {
    let at = |percent| {
        let s = setup(letter(HP), Orientation::Portrait, Scale::Custom(percent));
        place((100.0, 100.0), &s)
    };
    assert_eq!(at(50).scale, 0.5);
    assert_eq!(at(1).scale, 0.01);
    assert_eq!(at(0).scale, 0.01);
    assert_eq!(at(400).scale, 4.0);
    assert_eq!(at(1000).scale, 4.0);
    // 400 x 400 fits; centred.
    assert!(close(at(400).rect, [106.0, 196.0, 506.0, 596.0]));
    assert!(!at(400).cut);
    // A tiny page stays on the sheet, centred.
    let tiny = at(1).rect;
    assert!(close(tiny, [305.5, 395.5, 306.5, 396.5]), "{tiny:?}");
}

#[test]
fn orientation_turns_the_pages_it_asks_for() {
    let portrait_page = (300.0, 500.0);
    let wide_page = (500.0, 300.0);
    let turned = |o, size, paper: Paper| place(size, &setup(paper, o, Scale::Fit)).turns == 1;
    let up = letter(HP);
    assert!(!turned(Orientation::Automatic, portrait_page, up.clone()));
    assert!(turned(Orientation::Automatic, wide_page, up.clone()));
    assert!(!turned(Orientation::Portrait, wide_page, up.clone()));
    assert!(turned(Orientation::Landscape, portrait_page, up.clone()));
    // A square page isn't turned by Automatic.
    assert!(!turned(Orientation::Automatic, (400.0, 400.0), up));
    // Paper wider than it is tall (Ledger): held sideways as it comes.
    let ledger = Paper {
        id: "Ledger".into(),
        label: "Ledger (17 × 11 in)".into(),
        size: (1224.0, 792.0),
        margins: None,
    };
    assert!(turned(
        Orientation::Automatic,
        portrait_page,
        ledger.clone()
    ));
    assert!(!turned(Orientation::Automatic, wide_page, ledger.clone()));
    assert!(turned(Orientation::Portrait, wide_page, ledger.clone()));
    assert!(!turned(Orientation::Landscape, wide_page, ledger));
}

#[test]
fn unknown_margins_keep_a_quarter_inch_clear() {
    let s = setup(letter(None), Orientation::Automatic, Scale::Fit);
    let p = place((612.0, 792.0), &s);
    // 576 x 756: the width limits.
    assert!((p.scale - 576.0 / 612.0).abs() < 1e-5, "{p:?}");
    assert_eq!(p.rect[0], 18.0);
    assert!((p.rect[2] - 594.0).abs() < 0.01);
    assert_eq!(letter(None).margins_or_assumed(), [18.0; 4]);
}

#[test]
fn uneven_margins_keep_a_page_inside_the_printable_area() {
    // A deep top margin pushes a page centred on the sheet down below it.
    let paper = letter(Some([100.0, 12.0, 12.0, 12.0]));
    let s = setup(paper, Orientation::Portrait, Scale::ActualSize);
    let p = place((500.0, 600.0), &s);
    assert!(!p.cut);
    assert!(close(p.rect, [56.0, 92.0, 556.0, 692.0]), "{p:?}");
}

/// A page scaled to the printable area can come out a hair larger or smaller than it
/// in floating point: placed all the same, inside the area. The margins the user's HP
/// reports over IPP, 423 hundredths of a millimetre, made clamping its start panic.
#[test]
fn a_page_filling_the_printable_area_is_placed_whatever_the_rounding() {
    let hp = Some([423.0 / 2540.0 * 72.0; 4]);
    let sizes = [
        (612.0, 792.0),
        (792.0, 612.0),
        (595.28, 841.89),
        (842.0, 1191.0),
        (100.0, 100.0),
        (588.02, 768.02),
    ];
    let m = 423.0 / 2540.0 * 72.0;
    let orientations = [
        Orientation::Automatic,
        Orientation::Portrait,
        Orientation::Landscape,
    ];
    for orientation in orientations {
        for scale in [Scale::ShrinkOversized, Scale::Fit, Scale::ActualSize] {
            for size in sizes {
                let p = place(size, &setup(letter(hp), orientation, scale));
                let [x0, y0, x1, y1] = p.rect;
                let inside = x0 >= m - 0.01 && y0 >= m - 0.01;
                let inside = inside && x1 <= 612.0 - m + 0.01 && y1 <= 792.0 - m + 0.01;
                assert!(inside || p.cut, "{size:?} {orientation:?} {scale:?}: {p:?}");
            }
        }
    }
}

#[test]
fn a_huge_page_shrinks_onto_the_sheet() {
    // A0 on Letter.
    let s = setup(letter(HP), Orientation::Automatic, Scale::ShrinkOversized);
    let p = place((2384.0, 3370.0), &s);
    assert!(!p.cut && p.turns == 0);
    let [x0, y0, x1, y1] = p.rect;
    assert!(x0 >= 12.0 - 0.01 && y0 >= 12.0 - 0.01, "{p:?}");
    assert!(x1 <= 600.0 + 0.01 && y1 <= 780.0 + 0.01, "{p:?}");
}

#[test]
fn the_matrix_puts_the_page_in_its_box_with_its_top_to_the_left_when_turned() {
    let s = setup(letter(HP), Orientation::Automatic, Scale::ShrinkOversized);
    let size = (288.0, 216.0);
    let p = place(size, &s);
    let m = p.matrix(size);
    let r = mx::transform_rect(m, [0.0, 0.0, size.0, size.1]);
    assert!(close(r, p.rect), "{r:?} {p:?}");
    // The page's top-left corner goes to the box's bottom-left, its top-right to the
    // box's top-left: the top runs up the left side.
    let (x, y) = mx::apply(m, 0.0, size.1);
    assert!((x - p.rect[0]).abs() < 0.01 && (y - p.rect[1]).abs() < 0.01);
    let (x, y) = mx::apply(m, size.0, size.1);
    assert!((x - p.rect[0]).abs() < 0.01 && (y - p.rect[3]).abs() < 0.01);
}

/// Turned twice, a page's top runs along the bottom of its box; three times, up its
/// right side.
#[test]
fn the_matrix_turns_a_page_any_number_of_quarter_turns() {
    let size = (300.0, 200.0);
    for (turns, rect, top_left, top_right) in [
        (2, [10.0, 20.0, 160.0, 120.0], (160.0, 20.0), (10.0, 20.0)),
        (3, [10.0, 20.0, 110.0, 170.0], (110.0, 170.0), (110.0, 20.0)),
    ] {
        let p = Placed {
            sheet: (612.0, 792.0),
            turns,
            scale: 0.5,
            rect,
            cut: false,
        };
        let m = p.matrix(size);
        let r = mx::transform_rect(m, [0.0, 0.0, size.0, size.1]);
        assert!(close(r, rect), "{turns}: {r:?}");
        let (x, y) = mx::apply(m, 0.0, size.1);
        assert!((x - top_left.0).abs() < 0.01 && (y - top_left.1).abs() < 0.01);
        let (x, y) = mx::apply(m, size.0, size.1);
        assert!((x - top_right.0).abs() < 0.01 && (y - top_right.1).abs() < 0.01);
    }
}

fn several(paper: Paper, orientation: Orientation, pages: u8, order: PageOrder) -> PageSetup {
    PageSetup {
        per_sheet: PerSheet {
            pages,
            order,
            borders: false,
        },
        ..setup(paper, orientation, Scale::ShrinkOversized)
    }
}

const LETTER: (f32, f32) = (612.0, 792.0);

/// Two upright pages a sheet: side by side on a sheet held sideways, each turned onto
/// the paper, the first at the paper's bottom (the left as it is held), each fitted to
/// half the printable area.
#[test]
fn two_upright_pages_go_side_by_side_on_a_sheet_held_sideways() {
    let s = several(letter(HP), Orientation::Automatic, 2, PageOrder::Across);
    let plan = sheets(&[LETTER; 3], &s);
    assert_eq!(plan.len(), 2);
    let first = &plan[0];
    assert!(first.sideways);
    assert_eq!(first.size, LETTER);
    // Held sideways the printable area is 768 by 588: each half 384 by 588.
    let k = 384.0 / 612.0;
    let h = 792.0 * k;
    let (y0, y1) = (12.0 + (588.0 - h) / 2.0, 12.0 + (588.0 + h) / 2.0);
    let [(0, a), (1, b)] = first.pages[..] else {
        panic!("{first:?}");
    };
    assert!(a.turns == 1 && b.turns == 1 && !a.cut);
    assert!((a.scale - k).abs() < 1e-5, "{a:?}");
    let (x0, x1) = (612.0 - y1, 612.0 - y0);
    assert!(close(a.rect, [x0, 12.0, x1, 396.0]), "{a:?}");
    assert!(close(b.rect, [x0, 396.0, x1, 780.0]), "{b:?}");
    // The third alone on the second sheet, in the first place.
    let [(2, c)] = plan[1].pages[..] else {
        panic!("{:?}", plan[1]);
    };
    assert!(close(c.rect, a.rect));
}

/// The places' centres on a sheet held as it comes, by page: left to right as `x`
/// grows, top to bottom as `y` falls.
fn centres(plan: &SheetPlan) -> Vec<(f32, f32)> {
    let c = |p: &Placed| ((p.rect[0] + p.rect[2]) / 2.0, (p.rect[1] + p.rect[3]) / 2.0);
    plan.pages.iter().map(|(_, p)| c(p)).collect()
}

#[test]
fn the_pages_fill_the_places_in_the_order_chosen() {
    // The places' middles: left and right, top and bottom.
    let (l, r, t, b) = (159.0, 453.0, 588.0, 204.0);
    for (order, want) in [
        (PageOrder::Across, [(l, t), (r, t), (l, b), (r, b)]),
        (PageOrder::AcrossFromRight, [(r, t), (l, t), (r, b), (l, b)]),
        (PageOrder::Down, [(l, t), (l, b), (r, t), (r, b)]),
        (PageOrder::DownFromRight, [(r, t), (r, b), (l, t), (l, b)]),
    ] {
        let s = several(letter(HP), Orientation::Portrait, 4, order);
        let plan = sheets(&[(100.0, 100.0); 4], &s);
        let got = centres(&plan[0]);
        let near = got
            .iter()
            .zip(want)
            .all(|(a, b)| (a.0 - b.0).abs() < 0.01 && (a.1 - b.1).abs() < 0.01);
        assert!(near, "{order:?}: {got:?}");
    }
    // Held sideways, the order is as it is read: the second page right of the first,
    // which is up the paper.
    let s = several(letter(HP), Orientation::Landscape, 4, PageOrder::Across);
    let plan = sheets(&[(100.0, 100.0); 4], &s);
    assert!(plan[0].sideways);
    let c = centres(&plan[0]);
    assert!(c[1].1 > c[0].1 && (c[1].0 - c[0].0).abs() < 0.01, "{c:?}");
    // The third under the first: nearer the paper's right edge.
    assert!(c[2].0 > c[0].0 && (c[2].1 - c[0].1).abs() < 0.01, "{c:?}");
}

/// Each count's grid, its longer side along the sheet's longer side as held: upright,
/// columns by rows; sideways, the paper's columns are the rows as held.
#[test]
fn each_count_has_its_grid() {
    let distinct = |v: Vec<f32>| {
        let mut v: Vec<i32> = v.into_iter().map(|x| x.round() as i32).collect();
        v.sort_unstable();
        v.dedup();
        v.len()
    };
    let grid = |plan: &SheetPlan| {
        let c = centres(plan);
        (
            distinct(c.iter().map(|p| p.0).collect()),
            distinct(c.iter().map(|p| p.1).collect()),
        )
    };
    let small = [(100.0, 100.0); 16];
    for (n, upright, sideways) in [
        (2, (1, 2), (1, 2)),
        (4, (2, 2), (2, 2)),
        (6, (2, 3), (2, 3)),
        (9, (3, 3), (3, 3)),
        (16, (4, 4), (4, 4)),
    ] {
        let s = several(letter(HP), Orientation::Portrait, n, PageOrder::Across);
        let plan = sheets(&small[..n as usize], &s);
        assert_eq!(plan.len(), 1, "{n}");
        assert_eq!(s.per_sheet.count(), n as usize);
        assert!(!plan[0].sideways);
        assert_eq!(grid(&plan[0]), upright, "{n} upright");
        // Held sideways, the grid turns with the sheet: on the paper it is the same.
        let s = several(letter(HP), Orientation::Landscape, n, PageOrder::Across);
        let plan = sheets(&small[..n as usize], &s);
        assert!(plan[0].sideways);
        assert_eq!(grid(&plan[0]), sideways, "{n} sideways");
    }
    // A number between counts takes the next above it.
    let s = several(letter(HP), Orientation::Portrait, 3, PageOrder::Across);
    assert_eq!(s.per_sheet.count(), 4);
    assert_eq!(sheets(&small[..5], &s).len(), 2);
}

/// A page whose shape is the other way round from its place's is turned in it:
/// upright pages two a sheet held upright, wide ones two a sheet held sideways (turned
/// twice on the paper), and the one wide page among upright ones four a sheet.
#[test]
fn a_page_is_turned_in_a_place_the_other_way_round() {
    let s = several(letter(HP), Orientation::Portrait, 2, PageOrder::Across);
    let plan = sheets(&[LETTER; 2], &s);
    let (_, p) = plan[0].pages[0];
    assert!(!plan[0].sideways && p.turns == 1, "{p:?}");
    // Each place 588 by 384: the page turned, 792 by 612, fits by its height.
    assert!((p.scale - 384.0 / 612.0).abs() < 1e-5, "{p:?}");
    let s = several(letter(HP), Orientation::Landscape, 2, PageOrder::Across);
    let plan = sheets(&[(792.0, 612.0); 2], &s);
    assert!(plan[0].sideways && plan[0].pages[0].1.turns == 2);
    let s = several(letter(HP), Orientation::Automatic, 4, PageOrder::Across);
    let plan = sheets(&[LETTER, LETTER, (792.0, 612.0), LETTER], &s);
    assert!(!plan[0].sideways);
    let turns: Vec<u8> = plan[0].pages.iter().map(|(_, p)| p.turns).collect();
    assert_eq!(turns, [0, 0, 1, 0]);
}

/// Automatic holds the sheet the way the pages, upright, come out largest: wide pages
/// four a sheet on a sheet held sideways, upright ones on a sheet held upright.
#[test]
fn automatic_holds_the_sheet_the_way_its_pages_print_largest() {
    let s = several(letter(HP), Orientation::Automatic, 4, PageOrder::Across);
    let wide = sheets(&[(792.0, 612.0); 4], &s);
    assert!(wide[0].sideways);
    assert!(wide[0].pages.iter().all(|(_, p)| p.turns == 1));
    let upright = sheets(&[LETTER; 4], &s);
    assert!(!upright[0].sideways);
    assert!(upright[0].pages.iter().all(|(_, p)| p.turns == 0));
    // Square pages: as the paper comes.
    assert!(!sheets(&[(100.0, 100.0); 4], &s)[0].sideways);
    // Each sheet is held its own way: two upright pages side by side, two wide ones
    // one above the other.
    let s = several(letter(HP), Orientation::Automatic, 2, PageOrder::Across);
    let mixed = sheets(&[LETTER, LETTER, (792.0, 612.0), (792.0, 612.0)], &s);
    assert!(mixed[0].sideways && !mixed[1].sideways);
}

/// However many a sheet, held either way, every page is fitted inside the printable
/// area, in a place of its own, none cut.
#[test]
fn several_pages_stay_in_the_printable_area_apart() {
    let sizes = [
        LETTER,
        (792.0, 612.0),
        (595.28, 841.89),
        (2384.0, 3370.0),
        (100.0, 100.0),
        (50.0, 400.0),
    ];
    let uneven = Some([30.0, 12.0, 12.0, 50.0]);
    let papers = [letter(HP), letter(None), letter(uneven)];
    for paper in papers {
        let [t, r, b, l] = paper.margins_or_assumed();
        for o in [
            Orientation::Automatic,
            Orientation::Portrait,
            Orientation::Landscape,
        ] {
            for &n in &PAGES_PER_SHEET[1..] {
                let s = several(paper.clone(), o, n, PageOrder::DownFromRight);
                for sheet in sheets(&sizes.repeat(3), &s) {
                    let what = format!("{n} {o:?} {:?}", paper.margins);
                    for (i, (_, p)) in sheet.pages.iter().enumerate() {
                        let [x0, y0, x1, y1] = p.rect;
                        assert!(!p.cut, "{what}");
                        assert!(x0 >= l - 0.01 && y0 >= b - 0.01, "{what}: {p:?}");
                        assert!(x1 <= 612.0 - r + 0.01, "{what}: {p:?}");
                        assert!(y1 <= 792.0 - t + 0.01, "{what}: {p:?}");
                        for (_, q) in &sheet.pages[i + 1..] {
                            let apart = x1 <= q.rect[0] + 0.01
                                || q.rect[2] <= x0 + 0.01
                                || y1 <= q.rect[1] + 0.01
                                || q.rect[3] <= y0 + 0.01;
                            assert!(apart, "{what}: {p:?} {q:?}");
                        }
                    }
                }
            }
        }
    }
}

/// Borders are drawn with more than one page a sheet only.
#[test]
fn borders_only_with_several_pages_a_sheet() {
    let mut s = setup(letter(HP), Orientation::Automatic, Scale::ShrinkOversized);
    s.per_sheet.borders = true;
    assert!(!sheets(&[LETTER], &s)[0].borders);
    s.per_sheet.pages = 4;
    assert!(sheets(&[LETTER], &s)[0].borders);
}

fn booklet(paper: Paper, binding: Binding, sides: BookletSides) -> PageSetup {
    PageSetup {
        booklet: Some(Booklet { binding, sides }),
        ..setup(paper, Orientation::Automatic, Scale::ShrinkOversized)
    }
}

/// Each side's pages as it is held, left to right: up the paper on a sheet held
/// sideways, across it otherwise.
fn read_across(plan: &[SheetPlan]) -> Vec<Vec<usize>> {
    let side = |s: &SheetPlan| {
        let mut v: Vec<(f32, usize)> = (s.pages.iter())
            .map(|&(i, p)| match s.sideways {
                true => (p.rect[1], i),
                false => (p.rect[0], i),
            })
            .collect();
        v.sort_by(|a, b| a.0.total_cmp(&b.0));
        v.into_iter().map(|(_, i)| i).collect()
    };
    plan.iter().map(side).collect()
}

/// NEW-05: eight pages bound on the left: the first sheet's front the last page and
/// the first, its back the second and the second-last; the second sheet the middle
/// ones, so that the sheets folded and stacked read straight through.
#[test]
fn a_booklet_puts_its_pages_in_folding_order() {
    let s = booklet(letter(HP), Binding::Left, BookletSides::Both);
    let plan = sheets(&[LETTER; 8], &s);
    let want: [&[usize]; 4] = [&[7, 0], &[1, 6], &[5, 2], &[3, 4]];
    assert_eq!(read_across(&plan), want);
    assert!(plan.iter().all(|s| s.sideways && !s.borders));
    // Bound on the right, read from the right: each side mirrored.
    let s = booklet(letter(HP), Binding::Right, BookletSides::Both);
    let want: [&[usize]; 4] = [&[0, 7], &[6, 1], &[2, 5], &[4, 3]];
    assert_eq!(read_across(&sheets(&[LETTER; 8], &s)), want);
}

/// A booklet's pages are padded with blank places to a whole number of sheets: the
/// blanks come last, so a side can be left with one page or none.
#[test]
fn a_booklet_is_padded_to_whole_sheets_with_blanks_at_the_end() {
    let s = booklet(letter(HP), Binding::Left, BookletSides::Both);
    let five: [&[usize]; 4] = [&[0], &[1], &[2], &[3, 4]];
    assert_eq!(read_across(&sheets(&[LETTER; 5], &s)), five);
    // One page: its front on the right half, the back blank.
    let one = sheets(&[LETTER], &s);
    assert_eq!(one.len(), 2);
    assert_eq!(read_across(&one), [vec![0], vec![]]);
    assert!(one[1].sideways && one[1].size == LETTER);
    let [(0, p)] = one[0].pages[..] else {
        panic!("{one:?}");
    };
    // The right half as held is the paper's top half.
    assert!(p.rect[1] >= 396.0 - 0.01, "{p:?}");
    assert!(sheets(&[], &s).is_empty());
}

/// For a printer that prints one side: the fronts alone, then the backs alone, each
/// in the sheets' order.
#[test]
fn a_booklets_fronts_and_backs_print_alone() {
    let fronts = booklet(letter(HP), Binding::Left, BookletSides::Fronts);
    let want: [&[usize]; 2] = [&[7, 0], &[5, 2]];
    assert_eq!(read_across(&sheets(&[LETTER; 8], &fronts)), want);
    let backs = booklet(letter(HP), Binding::Left, BookletSides::Backs);
    let want: [&[usize]; 2] = [&[1, 6], &[3, 4]];
    assert_eq!(read_across(&sheets(&[LETTER; 8], &backs)), want);
    // Counted before the pages' sizes are known, and each side named.
    let b = fronts.booklet.unwrap();
    assert_eq!(b.sides_printed(8), 2);
    assert_eq!(b.side(1), (1, true));
    let b = backs.booklet.unwrap();
    assert_eq!(b.sides_printed(9), 3);
    assert_eq!(b.side(2), (2, false));
    let both = Booklet::default();
    assert_eq!(both.sides_printed(9), 6);
    assert_eq!(both.sides_printed(0), 0);
    assert_eq!((both.side(2), both.side(3)), ((1, true), (1, false)));
}

/// Both sides print flipped on the short edge, as the sheets are held sideways; the
/// fronts or backs alone on one side.
#[test]
fn a_booklet_prints_both_sides_flipped_on_the_short_edge() {
    let mut b = Booklet::default();
    assert_eq!(b.sides_used(), Sides::ShortEdge);
    b.sides = BookletSides::Fronts;
    assert_eq!(b.sides_used(), Sides::One);
    b.sides = BookletSides::Backs;
    assert_eq!(b.sides_used(), Sides::One);
}

/// Each page is fitted to half the sheet, larger or smaller, the two halves meeting at
/// the fold in the paper's middle.
#[test]
fn a_booklets_pages_meet_at_the_fold() {
    let s = booklet(letter(HP), Binding::Left, BookletSides::Both);
    let plan = sheets(&[LETTER, LETTER, (100.0, 100.0), (2384.0, 3370.0)], &s);
    // Held sideways, 792 by 612, 12 points clear: each half 384 by 588.
    let k = 384.0 / 612.0;
    let [(3, left), (0, right)] = plan[0].pages[..] else {
        panic!("{:?}", plan[0]);
    };
    assert!((right.scale - k).abs() < 1e-5, "{right:?}");
    assert!(right.turns == 1 && !right.cut);
    assert!((right.rect[1] - 396.0).abs() < 0.01, "{right:?}");
    assert!((left.rect[3] - 396.0).abs() < 0.01, "{left:?}");
    // A small page is enlarged to its half.
    let [(1, _), (2, small)] = plan[1].pages[..] else {
        panic!("{:?}", plan[1]);
    };
    assert!((small.scale - 3.84).abs() < 1e-4, "{small:?}");
}

/// Uneven margins: the halves are as wide as the narrower side allows, so the fold
/// stays in the paper's middle.
#[test]
fn uneven_margins_keep_a_booklets_fold_in_the_middle() {
    // Held sideways, the paper's bottom is at the left (12 clear), its top at the
    // right (30 clear): each half 366 wide.
    let paper = letter(Some([30.0, 12.0, 12.0, 50.0]));
    let s = booklet(paper, Binding::Left, BookletSides::Both);
    // Two pages: the first on the front's right half, the second on the back's left.
    let plan = sheets(&[LETTER; 2], &s);
    let [(0, right)] = plan[0].pages[..] else {
        panic!("{:?}", plan[0]);
    };
    let [(1, left)] = plan[1].pages[..] else {
        panic!("{:?}", plan[1]);
    };
    assert!((right.rect[1] - 396.0).abs() < 0.01, "{right:?}");
    assert!(right.rect[3] <= 792.0 - 30.0 + 0.01, "{right:?}");
    assert!((left.rect[3] - 396.0).abs() < 0.01, "{left:?}");
    assert!((left.scale - right.scale).abs() < 1e-5);
    assert!(
        (left.rect[1] - (792.0 - right.rect[3])).abs() < 0.01,
        "{left:?}"
    );
}

/// A page is never turned in its half: a wide page is fitted upright, as Acrobat does
/// (bindings along the top are for later).
#[test]
fn a_booklets_pages_are_not_turned_in_their_halves() {
    let s = booklet(letter(HP), Binding::Left, BookletSides::Both);
    let plan = sheets(&[(792.0, 612.0); 4], &s);
    for (_, p) in plan.iter().flat_map(|s| &s.pages) {
        assert_eq!(p.turns, 1, "{p:?}");
        assert!((p.scale - 384.0 / 792.0).abs() < 1e-5, "{p:?}");
    }
}

/// The booklet sets the holding and the size itself: the orientation, the scale and
/// pages per sheet change nothing. Paper listed wider than it is tall is held as it
/// comes.
#[test]
fn a_booklet_ignores_orientation_scale_and_pages_per_sheet() {
    let plain = booklet(letter(HP), Binding::Left, BookletSides::Both);
    let other = PageSetup {
        orientation: Orientation::Portrait,
        scale: Scale::ActualSize,
        per_sheet: PerSheet {
            pages: 4,
            order: PageOrder::DownFromRight,
            borders: true,
        },
        ..plain.clone()
    };
    let sizes = [LETTER; 6];
    assert_eq!(sheets(&sizes, &plain), sheets(&sizes, &other));
    let ledger = Paper {
        id: "Ledger".into(),
        label: "Ledger (17 × 11 in)".into(),
        size: (1224.0, 792.0),
        margins: HP,
    };
    let plan = sheets(&sizes, &booklet(ledger, Binding::Left, BookletSides::Both));
    assert!(plan.iter().all(|s| !s.sideways));
    // Six pages: the first sheet's front the first page alone, on the right half.
    let [(0, p)] = plan[0].pages[..] else {
        panic!("{:?}", plan[0]);
    };
    assert!(p.turns == 0 && p.rect[0] >= 612.0 - 0.01, "{p:?}");
    assert!(p.rect[2] <= 1224.0 - 12.0 + 0.01, "{p:?}");
}
