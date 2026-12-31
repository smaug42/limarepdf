use super::*;

/// The pieces of one word make one box, and its neighbours keep theirs: line grouping
/// reads one of two overlapping boxes as a line of its own, which split lines of old
/// print and of large scans.
#[test]
fn pieces_of_a_word_make_one_box() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    let mut ink = |x0: u32, y0: u32, x1: u32, y1: u32| {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Luma([0]));
            }
        }
    };
    // Three lines of four-letter words; letters 12 by 20 pixels, 4 apart.
    for top in [40, 90, 140] {
        for start in [20, 100, 200, 280] {
            for x in (start..start + 64).step_by(16) {
                // These two are drawn below.
                if (top, x) != (90, 100) && (top, x) != (140, 148) {
                    ink(x, top, x + 12, top + 20);
                }
            }
        }
    }
    // A letter whose lower part broke off and sits low, starting left of the word.
    ink(100, 90, 112, 99);
    ink(97, 101, 107, 115);
    // Facing sides that share no row: the gap between them is not filled.
    ink(148, 140, 160, 150);
    ink(163, 151, 175, 166);
    let boxes = find_words(&img, OcrLanguage::Latin).boxes;
    assert_eq!(boxes.len(), 12, "{boxes:?}");
    for (i, a) in boxes.iter().enumerate() {
        for b in &boxes[i + 1..] {
            let apart = a[2] <= b[0] || b[2] <= a[0] || a[3] <= b[1] || b[3] <= a[1];
            assert!(apart, "{a:?} overlaps {b:?}");
        }
    }
}

/// Arabic words of flat letters alone, as حسب or بعد, are found: the letter height is that
/// of words with a tall letter, as alef or lam, and they are about half as tall. In Latin
/// text, where it is the x-height, a group as flat is no word.
#[test]
fn arabic_words_of_flat_letters_are_found() {
    let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
    // Words 40 pixels wide, 20 apart: a flat body 18 high, five with a tall letter 34
    // high at their end, the fourth without, a dot under it.
    for (i, x) in (40..400).step_by(60).enumerate() {
        ink(&mut img, x, 66, x + 40, 84);
        if i != 3 {
            ink(&mut img, x + 34, 50, x + 40, 66);
        }
    }
    ink(&mut img, 237, 88, 243, 94);
    let WordBoxes {
        boxes: arabic, th, ..
    } = find_words(&img, OcrLanguage::Arabic);
    assert_eq!(th, 34.0);
    assert_eq!(arabic.len(), 6, "{arabic:?}");
    let flat = arabic.iter().find(|b| b[0] < 220.0 && b[2] > 260.0);
    assert!(flat.is_some_and(|b| b[3] - b[1] < 34.0), "{arabic:?}");
    let latin = find_words(&img, OcrLanguage::Latin).boxes;
    assert_eq!(latin.len(), 5, "{latin:?}");
}

/// Two lines whose letters touch are cut apart, each word to a box of its own line: as
/// one group two lines tall, they made one box, and line grouping chained the lines into
/// one (#340).
#[test]
fn lines_whose_letters_touch_are_cut_apart() {
    let mut img = GrayImage::from_pixel(400, 400, image::Luma([255]));
    // Two lines of four-letter words, letters 12 by 20 pixels, 4 apart; a stroke down
    // from a letter of the first meets one of the second.
    for top in [100, 124] {
        for start in [20, 100, 200, 280] {
            for x in (start..start + 64).step_by(16) {
                ink(&mut img, x, top, x + 12, top + 20);
            }
        }
    }
    ink(&mut img, 104, 120, 107, 124);
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 8, "{boxes:?}");
    assert!(boxes.iter().all(|b| b[3] - b[1] < 1.5 * th), "{boxes:?}");
}

/// A word of large print, its letters over two letter heights tall, and a picture keep
/// their boxes whole: neither has a waist between two bands of ink.
#[test]
fn a_tall_word_or_a_picture_is_not_cut() {
    let mut img = GrayImage::from_pixel(500, 700, image::Luma([255]));
    // Three lines of four-letter words, letters like n, 12 by 20: solid ones would be
    // left out of the letter height while there are others.
    for top in [300, 340, 380] {
        for start in [20, 100, 200, 280] {
            for x in (start..start + 64).step_by(16) {
                ink(&mut img, x, top, x + 12, top + 3);
                ink(&mut img, x, top, x + 3, top + 20);
                ink(&mut img, x + 9, top, x + 12, top + 20);
            }
        }
    }
    // HHHH, 50 high, its stems narrow beside its bars.
    for x in (20..164).step_by(36) {
        ink(&mut img, x, 100, x + 5, 150);
        ink(&mut img, x + 25, 100, x + 30, 150);
        ink(&mut img, x, 122, x + 30, 127);
    }
    // A disc 80 across, narrowing to its top and bottom.
    for y in 85..165 {
        for x in 360..440 {
            if (x as f32 - 399.5).hypot(y as f32 - 124.5) < 40.0 {
                img.put_pixel(x, y, image::Luma([0]));
            }
        }
    }
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 14, "{boxes:?}");
    let tall = boxes.iter().filter(|b| b[3] - b[1] > 2.0 * th);
    assert_eq!(tall.count(), 2, "{boxes:?}");
}

/// A word with accents over it and a letter rising and falling through them, as polytonic
/// Greek's, and a letter alone two letter heights tall keep their boxes whole: what is
/// over the waist is no row of words. The accents cut off were a line of their own, and
/// the word's print, under them in the word's line, was read in both.
#[test]
fn marks_over_a_word_or_a_letter_alone_are_not_cut_off() {
    let mut img = GrayImage::from_pixel(400, 600, image::Luma([255]));
    let n = |img: &mut GrayImage, x: u32, top: u32| {
        ink(img, x, top, x + 12, top + 3);
        ink(img, x, top, x + 3, top + 20);
        ink(img, x + 9, top, x + 12, top + 20);
    };
    // Letters like n, 12 by 20: a six-letter word, and a line of four-letter words.
    for x in (20..116).step_by(16) {
        n(&mut img, x, 100);
    }
    for start in [20, 100, 200, 280] {
        for x in (start..start + 64).step_by(16) {
            n(&mut img, x, 200);
        }
    }
    // The word's third letter rises and falls through its line, an accent on each side.
    ink(&mut img, 56, 78, 59, 134);
    ink(&mut img, 44, 83, 50, 91);
    ink(&mut img, 66, 83, 72, 91);
    // A letter alone like an f, a hook and a bar wide on its stem.
    ink(&mut img, 300, 78, 312, 86);
    ink(&mut img, 303, 78, 306, 134);
    ink(&mut img, 299, 100, 313, 108);
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 6, "{boxes:?}");
    let tall = boxes.iter().filter(|b| b[3] - b[1] > 2.0 * th);
    assert_eq!(tall.count(), 2, "{boxes:?}");
}

/// Inks four lines of four-letter words, 40 apart from `top`, letters 12 by 20 pixels and
/// 4 apart: a page whose letter height is 20.
fn body(img: &mut GrayImage, top: u32) {
    for top in (top..top + 160).step_by(40) {
        for start in [20, 100, 200, 280] {
            for x in (start..start + 64).step_by(16) {
                ink(img, x, top, x + 12, top + 20);
            }
        }
    }
}

/// Inks a line of small print at `top`: ten words of five letters 6 by 10 pixels, 2 apart
/// and 8 between words, the first of each reaching 5 higher.
fn small_line(img: &mut GrayImage, top: u32) {
    for start in (20..480).step_by(46) {
        ink(img, start, top - 5, start + 6, top + 10);
        for x in (start + 8..start + 38).step_by(8) {
            ink(img, x, top, x + 6, top + 10);
        }
    }
}

/// Short words with marks among their letters, as 9:00 or a.m., keep the page's size on a
/// page with small print: measured by their marks, they were taken for small print and
/// found again at its size (#345).
#[test]
fn words_with_marks_are_not_taken_for_small_print() {
    let mut img = GrayImage::from_pixel(800, 400, image::Luma([255]));
    body(&mut img, 40);
    // 9:00 a.m. on a line of its own: digits 28 high, the colon's dots 5 across, the
    // stops 4.
    for x in [20, 45, 61] {
        ink(&mut img, x, 192, x + 12, 220);
    }
    ink(&mut img, 36, 205, 41, 210);
    ink(&mut img, 36, 215, 41, 220);
    for x in [100, 124] {
        ink(&mut img, x, 200, x + 12, 220);
        ink(&mut img, x + 16, 216, x + 20, 220);
    }
    let mut page = find_words(&img, OcrLanguage::Latin).boxes;
    assert_eq!(page.len(), 18, "{page:?}");
    small_line(&mut img, 260);
    let WordBoxes {
        boxes, sizes, th, ..
    } = find_words(&img, OcrLanguage::Latin);
    assert!(sizes.iter().any(|&t| t < th), "{sizes:?}");
    let mut found: Vec<[f32; 4]> = boxes.into_iter().filter(|b| b[3] < 240.0).collect();
    let by_place = |a: &[f32; 4], b: &[f32; 4]| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap();
    page.sort_by(by_place);
    found.sort_by(by_place);
    assert_eq!(found, page);
}

/// Scraps the page's words left, with no word level beside them, are no words of small
/// print found on the page (#345).
#[test]
fn scraps_are_not_taken_for_small_print() {
    let mut img = GrayImage::from_pixel(800, 400, image::Luma([255]));
    body(&mut img, 40);
    small_line(&mut img, 260);
    // Strokes 24 by 12, flatter than the page's words, beyond the ends of two lines.
    let scraps = [[600.0, 44.0, 624.0, 56.0], [700.0, 124.0, 724.0, 136.0]];
    for s in scraps {
        ink(&mut img, s[0] as u32, s[1] as u32, s[2] as u32, s[3] as u32);
    }
    let WordBoxes {
        boxes, sizes, th, ..
    } = find_words(&img, OcrLanguage::Latin);
    assert!(sizes.iter().any(|&t| t < th), "{sizes:?}");
    let meets = |b: &[f32; 4]| {
        (scraps.iter()).any(|s| b[0] < s[2] && s[0] < b[2] && b[1] < s[3] && s[1] < b[3])
    };
    assert!(!boxes.iter().any(meets), "{boxes:?}");
}

/// Ink `img` from `x0`, `y0` to before `x1`, `y1`.
fn ink(img: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32) {
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, image::Luma([0]));
        }
    }
}

/// A square character like 口, 34 pixels wide and 40 high, from `x`, `y`.
fn square_box(img: &mut GrayImage, x: u32, y: u32) {
    ink(img, x, y, x + 34, y + 4);
    ink(img, x, y + 36, x + 34, y + 40);
    ink(img, x, y, x + 4, y + 40);
    ink(img, x + 30, y, x + 34, y + 40);
}

/// A line of square characters 40 pixels high, from x 30 to 532 of a page 600 wide,
/// without spaces: ten like 口 and one like L, which join up, then one in two halves that
/// don't, and a full stop low beside it, as far from it as a Chinese one.
fn square_line() -> GrayImage {
    let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
    for x in (30..430).step_by(40) {
        square_box(&mut img, x, 50);
    }
    ink(&mut img, 430, 50, 434, 90);
    ink(&mut img, 430, 86, 464, 90);
    ink(&mut img, 470, 50, 504, 68);
    ink(&mut img, 470, 69, 504, 86);
    ink(&mut img, 524, 80, 532, 88);
    img
}

/// Square characters make the boxes of their lines, from the first to the full stop: a
/// line of them without spaces joined up into a group too wide for a word, and a
/// character in pieces less tall than letters, were dropped, and a full stop left out.
/// So were flat ones, as ー or 一, too far from their neighbours to join up: the gap
/// they left read as a space.
#[test]
fn square_characters_make_line_boxes() {
    let mut img = square_line();
    // 口ー口, and 一口 starting a line.
    square_box(&mut img, 30, 150);
    ink(&mut img, 84, 168, 114, 172);
    square_box(&mut img, 134, 150);
    ink(&mut img, 30, 238, 60, 242);
    square_box(&mut img, 80, 220);
    let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Chinese);
    assert_eq!(th, 40.0);
    boxes.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
    let want = [
        [24.0, 46.0, 538.0, 94.0],
        [24.0, 146.0, 120.0, 194.0],
        [128.0, 146.0, 174.0, 194.0],
        [24.0, 216.0, 120.0, 264.0],
    ];
    assert_eq!(boxes, want);
}

/// A square character in pieces one above the other, as 열 or 二, makes one box: sharing
/// no row, they made two, and line grouping read the lower one as a line of its own,
/// so Korean lines were read twice.
#[test]
fn square_characters_in_stacked_pieces_make_one_box() {
    let mut img = GrayImage::from_pixel(600, 300, image::Luma([255]));
    // 口口 二 口口, the 二 in halves a pixel apart.
    for x in [30, 70, 210, 250] {
        square_box(&mut img, x, 50);
    }
    ink(&mut img, 130, 50, 164, 68);
    ink(&mut img, 130, 69, 164, 90);
    let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Chinese);
    assert_eq!(th, 40.0);
    boxes.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    let want = [
        [24.0, 46.0, 110.0, 94.0],
        [124.0, 46.0, 170.0, 94.0],
        [204.0, 46.0, 290.0, 94.0],
    ];
    assert_eq!(boxes, want);
}

/// Hangul syllables in pieces make one box each, the letter height being a piece's, half a
/// syllable: 는, a ㄴ over a ㅡ over a ㄴ, the ㅡ too wide for a flat mark, and 부, a ㅂ
/// over a ㅜ that the syllable beside joins first. Their pieces were a quarter of a letter
/// height apart, too far to join: the ㅡ was dropped and the ㅂ left a box of its own,
/// and line grouping read the pieces as lines of their own.
#[test]
fn hangul_syllables_in_pieces_make_one_box() {
    let mut img = GrayImage::from_pixel(400, 300, image::Luma([255]));
    // A word of three syllables, each a box over a box, as 모: the letter height is theirs.
    for x in [30, 70, 110] {
        for y in [50, 73] {
            ink(&mut img, x, y, x + 34, y + 3);
            ink(&mut img, x, y + 17, x + 34, y + 20);
            ink(&mut img, x, y, x + 3, y + 20);
            ink(&mut img, x + 31, y, x + 34, y + 20);
        }
    }
    // 는.
    for (top, bottom) in [(50, 66), (79, 93)] {
        ink(&mut img, 173, top, 176, bottom);
        ink(&mut img, 173, bottom - 3, 203, bottom);
    }
    ink(&mut img, 170, 71, 209, 75);
    // 부, then a syllable whose side facing the ㅜ is open by its bar, so their gap is not
    // filled.
    ink(&mut img, 245, 50, 248, 70);
    ink(&mut img, 268, 50, 271, 70);
    ink(&mut img, 248, 58, 268, 61);
    ink(&mut img, 248, 67, 268, 70);
    ink(&mut img, 240, 75, 282, 79);
    ink(&mut img, 259, 79, 263, 93);
    ink(&mut img, 286, 50, 320, 53);
    ink(&mut img, 317, 50, 320, 93);
    ink(&mut img, 286, 90, 320, 93);
    let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Korean);
    assert_eq!(th, 20.0);
    boxes.sort_by(|a, b| (a[0], a[1]).partial_cmp(&(b[0], b[1])).unwrap());
    let want = [
        [27.0, 48.0, 147.0, 95.0],
        [167.0, 48.0, 212.0, 95.0],
        [237.0, 48.0, 323.0, 95.0],
    ];
    assert_eq!(boxes, want);
}

/// Pieces join a group that grew after they were looked at: the ㅇ and ㅣ of 있 overlap
/// the ㅆ under them, joined with the ㅗ of 고 beside, too little to join, until the ㄱ of 고
/// joins those. They were two boxes, and the comma after them was read twice.
#[test]
fn pieces_join_a_group_grown_later() {
    let mut img = GrayImage::from_pixel(400, 300, image::Luma([255]));
    // A word of three syllables, each a box over a box: the letter height is theirs.
    for x in [150, 190, 230] {
        for y in [50, 73] {
            ink(&mut img, x, y, x + 34, y + 3);
            ink(&mut img, x, y + 17, x + 34, y + 20);
            ink(&mut img, x, y, x + 3, y + 20);
            ink(&mut img, x + 31, y, x + 34, y + 20);
        }
    }
    // 있: ㅇ and ㅣ, which join up, and ㅆ under them.
    ink(&mut img, 30, 50, 54, 53);
    ink(&mut img, 30, 69, 54, 72);
    ink(&mut img, 30, 50, 33, 72);
    ink(&mut img, 51, 50, 54, 72);
    ink(&mut img, 60, 47, 64, 74);
    ink(&mut img, 32, 77, 66, 80);
    ink(&mut img, 32, 92, 66, 95);
    ink(&mut img, 32, 77, 35, 95);
    ink(&mut img, 63, 77, 66, 95);
    // 고: ㅗ, joined up with the ㅆ, and ㄱ over it.
    ink(&mut img, 88, 67, 92, 92);
    ink(&mut img, 70, 92, 110, 96);
    ink(&mut img, 74, 52, 106, 55);
    ink(&mut img, 103, 52, 106, 78);
    let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Korean);
    assert_eq!(th, 20.0);
    boxes.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap());
    assert_eq!(
        boxes,
        [[27.0, 45.0, 113.0, 98.0], [147.0, 48.0, 267.0, 95.0]]
    );
}

/// A dash set apart by spaces joins the word beside it, starting a line or within one:
/// too flat for a word, it was dropped. A rule as flat with no word near stays out.
#[test]
fn spaced_dashes_join_the_word_beside_them() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    // — word — word, letters 12 by 20 pixels, 4 apart, and the spaces 10 wide.
    ink(&mut img, 20, 49, 56, 52);
    ink(&mut img, 136, 49, 172, 52);
    for x in [66, 82, 98, 114, 182, 198, 214, 230] {
        ink(&mut img, x, 40, x + 12, 60);
    }
    // A word, and a rule far from it.
    for x in [20, 36, 52, 68] {
        ink(&mut img, x, 100, x + 12, 120);
    }
    ink(&mut img, 200, 109, 240, 112);
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 3, "{boxes:?}");
    let holds = |x0: f32, x1: f32, y: f32| {
        (boxes.iter()).any(|b| b[0] <= x0 && x1 <= b[2] && b[1] <= y && y <= b[3])
    };
    assert!(holds(20.0, 56.0, 50.0), "{boxes:?}");
    assert!(holds(136.0, 172.0, 50.0), "{boxes:?}");
    let rule = |b: &[f32; 4]| b[1] > 90.0 && b[2] > 200.0;
    assert!(!boxes.iter().any(rule), "{boxes:?}");
}

/// A dash opening a line, as dialogue's in Ukrainian, joins the word after it when a
/// justified line sets the space between them wider than a letter height: it was dropped.
#[test]
fn a_dash_opening_a_line_joins_the_word_a_wide_space_after() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    // — word, letters 12 by 20 pixels, 4 apart, and the space 26 wide.
    ink(&mut img, 20, 49, 56, 52);
    for x in [82, 98, 114, 130] {
        ink(&mut img, x, 40, x + 12, 60);
    }
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 1, "{boxes:?}");
    assert!(boxes[0][0] <= 20.0 && boxes[0][2] >= 142.0, "{boxes:?}");
}

/// A flat piece a space from a word is no dash when it sits at the word's foot, as a piece
/// of an underline or a form's rule, or when it isn't solid, as a piece of a wave pattern:
/// joined, they were read as junk, and on patterned pages tied words to their neighbours.
#[test]
fn rules_and_pieces_of_patterns_are_no_dashes() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    // Two words of o's 12 by 20 pixels, 4 apart: the wave isn't solid, so solid letters
    // wouldn't count for the letter height.
    for top in [40, 100] {
        for x in [20, 36, 52, 68] {
            ink(&mut img, x, top, x + 12, top + 3);
            ink(&mut img, x, top + 17, x + 12, top + 20);
            ink(&mut img, x, top, x + 3, top + 20);
            ink(&mut img, x + 9, top, x + 12, top + 20);
        }
    }
    // At the first one's foot, a rule; beside the second, at its middle, a wave sloping
    // down a pixel every eight.
    ink(&mut img, 90, 57, 130, 60);
    for i in 0..40 {
        ink(&mut img, 90 + i, 104 + i / 8, 91 + i, 106 + i / 8);
    }
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Cyrillic);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 2, "{boxes:?}");
    assert!(boxes.iter().all(|b| b[2] < 90.0), "{boxes:?}");
}

/// A scanned table's rules are dark with grey edges: lifted as a pattern, they leave their
/// dark middles, in pieces where a tilted rule fades between rows of pixels. Joined up, a
/// piece was read as a line of its own over its row's words (#360).
#[test]
fn pieces_of_a_lifted_tables_rules_are_no_words() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    let shade = |img: &mut GrayImage, x0: u32, y0: u32, x1: u32, y1: u32, v: u8| {
        for y in y0..y1 {
            for x in x0..x1 {
                img.put_pixel(x, y, image::Luma([v]));
            }
        }
    };
    // Rules 4 pixels wide, grey at the edges and dark in the middle two: across at 30, 80
    // and 140, and down at 10, 200 and 390.
    let across = [30, 80, 140].map(|y| [10, y, 394, y + 4]);
    let down = [10, 200, 390].map(|x| [x, 30, x + 4, 144]);
    for (grey, edge) in [(140, 0), (60, 1)] {
        for [x0, y0, x1, y1] in across.into_iter().chain(down) {
            shade(&mut img, x0 + edge, y0 + edge, x1 - edge, y1 - edge, grey);
        }
    }
    // The middles fade to grey twice along the bottom rule, each time wider than a gap
    // between letters, and once down the middle one: a piece of each is left between,
    // joined where they cross.
    shade(&mut img, 144, 141, 156, 143, 140);
    shade(&mut img, 250, 141, 262, 143, 140);
    shade(&mut img, 201, 115, 203, 121, 140);
    // A word of four o's 12 by 20 pixels, 4 apart, in each cell: solid letters wouldn't
    // count for the letter height beside the piece.
    for top in [40, 100] {
        for start in [30, 220] {
            for x in (start..start + 64).step_by(16) {
                ink(&mut img, x, top, x + 12, top + 3);
                ink(&mut img, x, top + 17, x + 12, top + 20);
                ink(&mut img, x, top, x + 3, top + 20);
                ink(&mut img, x + 9, top, x + 12, top + 20);
            }
        }
    }
    let WordBoxes { boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
    assert_eq!(th, 20.0);
    assert_eq!(boxes.len(), 4, "{boxes:?}");
    assert!(boxes.iter().all(|b| b[3] < 130.0), "{boxes:?}");
}

/// Grain a pixel big between lines, as a photocopy's, is no dot: joined to the word below,
/// it stretched the word's box up towards the line above, and the lines were read as
/// one. A dot as big as an i's still joins.
#[test]
fn grain_above_a_word_is_no_dot() {
    let mut img = GrayImage::from_pixel(400, 200, image::Luma([255]));
    // Two lines of four-letter words, letters 12 by 20 pixels, 4 apart.
    for top in [40, 80] {
        for start in [20, 100, 180] {
            for x in (start..start + 64).step_by(16) {
                ink(&mut img, x, top, x + 12, top + 20);
            }
        }
    }
    // Over the first word of the second line, grain; over the second, a dot.
    for x in [26, 50, 70] {
        ink(&mut img, x, 70, x + 1, 71);
    }
    ink(&mut img, 120, 70, 124, 74);
    let WordBoxes { mut boxes, th, .. } = find_words(&img, OcrLanguage::Latin);
    assert_eq!(th, 20.0);
    boxes.sort_by(|a, b| (a[1], a[0]).partial_cmp(&(b[1], b[0])).unwrap());
    let tops: Vec<f32> = boxes.iter().map(|b| b[1]).collect();
    assert_eq!(tops, [38.0, 38.0, 38.0, 68.0, 78.0, 78.0], "{boxes:?}");
    assert_eq!(boxes[3][0], 97.0, "{boxes:?}");
}

/// Square characters fill the picture of their line as a line of letters does: it was
/// made as tall as letters with capitals and descenders, leaving them small.
#[test]
fn square_characters_fill_their_line_picture() {
    let ocr = Ocr::built_in(OcrLanguage::Chinese).unwrap();
    let found = ocr.find_lines(&square_line(), 0.0).unwrap();
    assert_eq!(found.pictures.len(), 1);
    let pic = &found.pictures[0];
    let filled = 40.0 / pic.crop.height() as f32;
    assert!(filled > 0.65, "{} of {}", 40, pic.crop.height());
}

/// A line is read the same whatever lines it is read with: each batch was padded to its
/// widest picture and the model reads the padding too, so a line read beside a much
/// longer one came out differently from the same line read alone (#362).
#[test]
fn a_line_is_read_the_same_whatever_it_is_read_with() {
    let mut p = Pdf::new();
    p.insert_blank(0, 600.0, 100.0).unwrap();
    let lines = [
        "via the U. S. Postal Service.",
        "The quick brown fox jumps over the lazy dog, then over the fence and far away.",
    ];
    for (i, l) in lines.iter().enumerate() {
        let y = 30.0 + 40.0 * i as f32;
        p.add_text(0, (16.0, y), l, FontChoice::default(), 10.0, [0.0; 3])
            .unwrap();
    }
    let hp = render::load(p.drawing_snapshot().unwrap(), None).unwrap();
    let page = render::Renderer::new(&hp)
        .render(0, OCR_DPI / 72.0)
        .unwrap();
    let ocr = Ocr::bundled().unwrap();
    let found = ocr.find_lines(&luma(page).unwrap(), 0.0).unwrap();
    let mut pictures = found.pictures();
    pictures.sort_by_key(|p| p.width());
    let [short, long] = pictures[..] else {
        panic!("{} lines found", pictures.len());
    };
    assert!(long.width() > 2 * short.width());
    let alone = ocr.read_pictures(&[short]).unwrap().remove(0);
    for with in [[short, long], [short, short]] {
        let (chars, sure, _) = ocr.read_pictures(&with).unwrap().remove(0);
        assert_eq!(chars, alone.0);
        assert!((sure - alone.1).abs() < 1e-5, "{sure} for {}", alone.1);
    }
}

/// Arabic is read half as wide again as its height makes it, and its steps still land
/// where they are on the page: at its own width, the model left letters out of a long
/// line.
#[test]
fn arabic_lines_are_read_wider() {
    let mut img = GrayImage::from_pixel(600, 200, image::Luma([255]));
    for x in (30..530).step_by(50) {
        ink(&mut img, x, 80, x + 36, 100);
    }
    let picture = |l| {
        let mut found = Ocr::built_in(l).unwrap().find_lines(&img, 0.0).unwrap();
        assert_eq!(found.pictures.len(), 1);
        found.pictures.remove(0)
    };
    let (latin, arabic) = (picture(OcrLanguage::Latin), picture(OcrLanguage::Arabic));
    assert_eq!(arabic.crop, latin.crop);
    let wider = arabic.image.width() as f32 / latin.image.width() as f32;
    assert!((wider - 1.5).abs() < 0.01, "{wider}");
    let end = |p: &LinePicture| p.at(p.image.width() as usize / STEP as usize);
    let (a, l) = (end(&arabic), end(&latin));
    assert!((a - l).abs() < STEP as f32, "{a} for {l}");
}

/// ocrs is given the words with one of their median height in the middle place, where it
/// takes the median from, and the others as they were.
#[test]
fn ocrs_is_given_the_median_height_in_the_middle() {
    let rect = |h: f32| RotatedRect::from_rect(RectF::from_tlbr(0.0, 0.0, h, 10.0));
    let heights = |rects: &[RotatedRect]| rects.iter().map(|r| r.height()).collect::<Vec<_>>();
    let mut rects: Vec<RotatedRect> = [30.0, 50.0, 40.0, 10.0, 20.0].map(rect).into();
    median_in_middle(&mut rects);
    assert_eq!(heights(&rects), [40.0, 50.0, 30.0, 10.0, 20.0]);
    // Already there, it stays.
    let mut rects: Vec<RotatedRect> = [50.0, 10.0, 40.0, 30.0].map(rect).into();
    median_in_middle(&mut rects);
    assert_eq!(heights(&rects), [50.0, 10.0, 40.0, 30.0]);
}

/// Lines found along one printed line are made one, not those above or below it, nor
/// beside it: Arabic words found in pieces made lines of their own along the one printed,
/// read two or three times.
#[test]
fn lines_found_over_one_another_are_made_one() {
    let printed = vec![[10.0, 100.0, 60.0, 150.0], [70.0, 100.0, 140.0, 150.0]];
    let over = vec![[55.0, 112.0, 80.0, 140.0]];
    let below = vec![[10.0, 160.0, 140.0, 210.0]];
    let a_little = vec![[30.0, 196.0, 60.0, 226.0]];
    let beside = vec![[200.0, 100.0, 260.0, 150.0]];
    let found = vec![
        printed.clone(),
        below.clone(),
        over.clone(),
        a_little.clone(),
        beside.clone(),
    ];
    let lines = joined(found, 0.0, f32::min);
    assert_eq!(lines, [[printed, over].concat(), below, a_little, beside]);
    // Made one, two lines can overlap a third passed over before, beside the first: it
    // is joined to them too.
    let (first, third) = (
        vec![[10.0, 100.0, 60.0, 150.0]],
        vec![[50.0, 100.0, 150.0, 150.0]],
    );
    let low = vec![[100.0, 130.0, 140.0, 160.0]];
    let found = vec![first.clone(), low.clone(), third.clone()];
    let lines = joined(found, 0.0, f32::min);
    assert_eq!(lines, [[first, third, low].concat()]);
    // Two long lines sloping, one below the other: their boxes overlap by most of their
    // height, but level along their slope they don't, and they are kept apart.
    let sloping = |y0: f32| -> Vec<[f32; 4]> {
        (0..10)
            .map(|i| (i * 100) as f32)
            .map(|x| [x, y0 + 0.1 * x, x + 90.0, y0 + 50.0 + 0.1 * (x + 90.0)])
            .collect()
    };
    let sloping = vec![sloping(100.0), sloping(160.0)];
    assert_eq!(joined(sloping, 0.1, f32::min).len(), 2);
    // A short line beside a tall heading, down half its height, is one with it by the less
    // tall one's height, and kept apart by the taller one's.
    let heading = vec![[10.0, 100.0, 300.0, 200.0]];
    let short = vec![[250.0, 160.0, 400.0, 200.0]];
    let found = vec![heading.clone(), short.clone()];
    assert_eq!(joined(found.clone(), 0.0, f32::min).len(), 1);
    assert_eq!(joined(found, 0.0, f32::max), [heading, short]);
}

/// The words of two lines ocrs chained into one, as those of lines whose letters touch,
/// are split into the rows they lie in, each in order across; a sloping line's words, and
/// a word sitting a little high, stay in one row (#340).
#[test]
fn words_of_lines_chained_into_one_are_split_into_rows() {
    let word = |x: f32, y: f32| [x, y, x + 50.0, y + 20.0];
    let line = vec![
        word(10.0, 100.0),
        word(70.0, 124.0),
        word(130.0, 100.0),
        word(10.0, 124.0),
        word(70.0, 96.0),
    ];
    let high = vec![word(10.0, 100.0), word(70.0, 96.0), word(130.0, 100.0)];
    let low = vec![word(10.0, 124.0), word(70.0, 124.0)];
    assert_eq!(in_rows(line, 0.0), [high, low]);
    // Sloping by 0.2, a long line's words lie 12 lower each, more than its height.
    let at = |i: usize| word(60.0 * i as f32, 100.0 + 12.0 * i as f32);
    let sloping: Vec<[f32; 4]> = (0..5).map(at).collect();
    assert_eq!(in_rows(sloping.clone(), 0.2), [sloping]);
}

/// The lines of an address beside a letterhead's heading two lines tall, which ocrs
/// chained with the heading's words, are read each as one: split into rows, a row of
/// the heading's words and the address's overlapped the address line below it by half
/// that line's height, and was made one with it.
#[test]
fn address_lines_beside_a_tall_heading_stay_apart() {
    // ocrs's lines across the letterhead of a fax at 200 dpi (FUNSD 83772145): the
    // heading at the left and the right, the address between them.
    let found: Vec<Vec<[f32; 4]>> = [
        &[
            [118, 158, 162, 186],
            [168, 158, 202, 186],
            [210, 156, 262, 186],
            [278, 156, 288, 172],
            [292, 156, 302, 184],
            [318, 152, 372, 182],
            [1058, 134, 1092, 162],
            [1104, 136, 1112, 162],
            [1116, 134, 1156, 160],
            [1196, 132, 1214, 158],
            [1238, 130, 1278, 158],
        ][..],
        &[
            [114, 204, 236, 244],
            [236, 194, 310, 216],
            [460, 174, 532, 220],
            [688, 186, 724, 206],
            [726, 186, 818, 206],
            [924, 162, 968, 206],
        ],
        &[
            [168, 220, 254, 268],
            [482, 206, 622, 258],
            [626, 218, 760, 254],
            [766, 224, 794, 254],
            [800, 218, 930, 254],
            [938, 230, 1008, 254],
            [1130, 210, 1142, 266],
            [1186, 234, 1272, 272],
            [1320, 246, 1328, 266],
        ],
        &[
            [304, 276, 310, 296],
            [612, 266, 664, 294],
            [668, 266, 756, 294],
            [760, 268, 814, 300],
            [818, 268, 884, 294],
        ],
        &[
            [140, 274, 286, 320],
            [304, 308, 310, 330],
            [646, 302, 704, 328],
            [706, 302, 772, 328],
            [776, 304, 850, 328],
            [1158, 286, 1300, 322],
            [1320, 272, 1328, 298],
        ],
        &[
            [546, 336, 698, 368],
            [702, 338, 810, 362],
            [812, 336, 950, 362],
            [1130, 332, 1318, 348],
        ],
        &[[40, 160, 70, 280]],
        &[[1140, 208, 1328, 248]],
        &[[114, 244, 120, 260]],
        &[[114, 276, 120, 292]],
    ]
    .iter()
    .map(|l| l.iter().map(|w| w.map(|v| v as f32)).collect())
    .collect();
    // The address line a word is of, if it is one: between the heading's.
    let address = |w: &[f32; 4]| {
        let between = w[0] > 440.0 && w[2] < 1020.0;
        (1..6).find(|&i| between && found[i].contains(w))
    };
    let lines = rows_of(found.clone(), 0.0);
    for l in &lines {
        let mut of: Vec<usize> = l.iter().filter_map(address).collect();
        of.dedup();
        assert!(of.len() <= 1, "{of:?}: {lines:?}");
    }
}

/// A piece of a line that ocrs found again as a line of its own, in that line's row, is
/// made one with it, so it is read once: on Buies 1884, p. 373, "quatre genr es" was read
/// with "genres" over it (#360). The line set close under it stays apart.
#[test]
fn a_piece_of_a_line_found_again_is_one_with_it() {
    // Words 66 high, the piece a little less tall, and the line under 56 lower.
    let row = |y: f32| -> Vec<[f32; 4]> {
        (0..11)
            .map(|i| 130.0 + 176.0 * i as f32)
            .map(|x| [x, y, x + 160.0, y + 66.0])
            .collect()
    };
    let (line, under) = (row(685.0), row(741.0));
    let piece = vec![[786.3, 684.2, 1027.7, 743.8]];
    let lines = rows_of(vec![line.clone(), piece.clone(), under.clone()], 0.0);
    assert_eq!(lines, [[line, piece].concat(), under]);
}

/// Words found that no letter was read in, nothing or digits, are told apart, to be read
/// alone, but for dots and specks: read as part of an Arabic line, the model left out
/// numbers, or some of their digits.
#[test]
fn words_no_letter_was_read_in_are_found() {
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: GrayImage::new(1, 1),
        rows: 0..1,
        x0: 0.0,
        scale: 1.0,
    };
    // Steps 8 pixels wide: their middles at 4, 12, 20 and so on.
    let found = [
        [10.0, 10.0, 50.0, 40.0],
        [60.0, 12.0, 90.0, 38.0],
        [100.0, 10.0, 140.0, 40.0],
        [92.0, 10.0, 98.0, 16.0],
        [150.0, 10.0, 180.0, 40.0],
    ];
    let chars = [
        ('a', 2, 2),
        ('b', 4, 5),
        (' ', 6, 8),
        (' ', 11, 11),
        ('c', 13, 13),
        ('d', 15, 16),
        (' ', 17, 17),
        ('4', 19, 19),
        ('2', 21, 21),
    ];
    let words = [[60.0, 12.0, 90.0, 38.0], [150.0, 10.0, 180.0, 40.0]];
    assert_eq!(without_letters(&found, 0.0, &pic, &chars), words);
    // Nothing read, the line is no text.
    assert!(without_letters(&found, 0.0, &pic, &[(' ', 3, 3)]).is_empty());
    // Steps back from where they are on the page.
    let steps = (pic.step(100.0), pic.step(108.0), pic.step(2.0));
    assert_eq!(steps, (12, 13, 0));
}

/// A character is as sure as the likeliest step it was read at, and a word as its least
/// sure character, but for Chinese and Japanese characters, each as of itself (#353).
/// The steps between characters, as likely nothing as the character beside, don't count.
#[test]
fn a_word_is_as_sure_as_its_least_sure_character() {
    let page = GrayImage::from_pixel(120, 40, image::Luma([255]));
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: page.clone(),
        rows: 5..35,
        x0: 0.0,
        scale: 1.0,
    };
    let chars = [
        ('a', 1, 2),
        ('b', 4, 4),
        (' ', 6, 6),
        ('漢', 8, 8),
        ('字', 10, 11),
    ];
    let likely = [0.9, 0.5, 0.97, 0.5, 0.6, 0.5, 0.9, 0.5, 0.99, 0.5, 0.3, 0.6];
    let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &likely), &[]);
    let read: Vec<(&str, &[f32])> = (words.iter())
        .map(|w| (w.text.as_str(), w.sure.as_slice()))
        .collect();
    assert_eq!(read, [("ab", &[0.6, 0.6][..]), ("漢字", &[0.99, 0.6][..])]);
    let pieces = |w: &OcrWord| w.pieces();
    assert_eq!(pieces(&words[0]), [("ab".to_string(), true)]);
    assert_eq!(
        pieces(&words[1]),
        [("漢".to_string(), false), ("字".to_string(), true)]
    );
}

/// Words keep the gap between them when the model reads the space late, in the next
/// word's first letter: their boxes touched, and the text read back ran them together.
#[test]
fn words_are_cut_in_the_gap_between_them() {
    let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
    for x in (10..50).chain(66..100) {
        for y in 10..30 {
            page.put_pixel(x, y, image::Luma([0]));
        }
    }
    // Steps 8 pixels wide: their middles at 4, 12, 20 and so on.
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: page.clone(),
        rows: 5..35,
        x0: 0.0,
        scale: 1.0,
    };
    let chars = [
        ('a', 2, 2),
        ('b', 5, 5),
        (' ', 8, 8),
        ('c', 9, 9),
        ('d', 11, 11),
    ];
    let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), &[]);
    let read: Vec<(&str, f32, f32)> = (words.iter())
        .map(|w| (w.text.as_str(), w.bbox[0], w.bbox[2]))
        .collect();
    assert_eq!(read, [("ab", 10.0, 50.0), ("cd", 66.0, 100.0)]);
    // Without the space, the gap between the words found on the page parts them.
    let found = [[64.0, 8.0, 102.0, 32.0], [8.0, 8.0, 52.0, 32.0]];
    assert_eq!(gaps(&found), [(58.0, 12.0)]);
    let chars = [('a', 2, 2), ('b', 5, 5), ('c', 9, 9), ('d', 11, 11)];
    let words = line_words(
        &page,
        [0.0, 5.0, 120.0, 35.0],
        &pic,
        (&chars, &[]),
        &gaps(&found),
    );
    let read: Vec<(&str, f32, f32)> = (words.iter())
        .map(|w| (w.text.as_str(), w.bbox[0], w.bbox[2]))
        .collect();
    assert_eq!(read, [("ab", 10.0, 50.0), ("cd", 66.0, 100.0)]);
    // A gap beside a space read, even one placed late, is that space.
    let chars = [
        ('a', 2, 2),
        ('b', 5, 5),
        (' ', 8, 8),
        ('c', 9, 9),
        ('d', 10, 10),
        ('e', 11, 11),
    ];
    let text = |gaps: &[(f32, f32)]| -> Vec<String> {
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), gaps);
        words.into_iter().map(|w| w.text).collect()
    };
    for g in [58.0, 80.0] {
        assert_eq!(text(&[(g, 12.0)]), ["ab", "cde"]);
    }
    // Another gap parts words only if about as wide as the space's.
    assert_eq!(text(&[(58.0, 12.0), (88.0, 4.0)]), ["ab", "cde"]);
    assert_eq!(text(&[(58.0, 12.0), (88.0, 10.0)]), ["ab", "cd", "e"]);
    // Words found overlapping or touching leave no gap.
    assert!(gaps(&[
        [8.0, 8.0, 60.0, 32.0],
        [60.0, 8.0, 102.0, 32.0],
        [30.0, 8.0, 50.0, 32.0]
    ])
    .is_empty());
}

/// Ink past a gap beside a word that the model read nothing in is parted from it, as a
/// tick box beside a label (#234); a letter's thin stroke across, drawn grey by a scan,
/// fills the gap between its uprights, and the letter stays whole (failed: a Korean scan's
/// 는, read at its first upright, lost the rest, and lines fell apart read back).
#[test]
fn a_gap_parting_a_word_from_ink_beside_it_is_paper() {
    // A letter 10 pixels wide, then uprights 30 to 32 and 44 to 46, 12 apart.
    let page = |across: u8| {
        let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
        for x in (10..20).chain(30..32).chain(44..46) {
            for y in 10..30 {
                page.put_pixel(x, y, image::Luma([0]));
            }
        }
        for x in 32..44 {
            for y in 19..21 {
                page.put_pixel(x, y, image::Luma([across]));
            }
        }
        page
    };
    // Steps 8 pixels wide: their middles at 4, 12, 20 and so on. The second letter is
    // read at 28, before its first upright.
    let chars = [('a', 1, 1), ('b', 3, 3)];
    let ends = |page: GrayImage| {
        let pic = LinePicture {
            image: GrayImage::new(1, 1),
            crop: page.clone(),
            rows: 5..35,
            x0: 0.0,
            scale: 1.0,
        };
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, (&chars, &[]), &[]);
        (words.iter())
            .map(|w| (w.text.clone(), w.bbox[0], w.bbox[2]))
            .collect::<Vec<_>>()
    };
    // Paper between: the upright past it is parted.
    assert_eq!(ends(page(255)), [("ab".to_string(), 10.0, 32.0)]);
    // A grey stroke across, lighter than halfway: the letter is whole.
    assert_eq!(ends(page(160)), [("ab".to_string(), 10.0, 46.0)]);
}

/// Chinese and Japanese, written without spaces, read as one word between gaps about as
/// wide as the line is tall: the gaps between their characters, and spaces the model
/// reads between them, cut a line into a word a character.
#[test]
fn chinese_and_japanese_are_read_without_spaces() {
    // Characters 20 pixels wide, 6 apart, then two more after a wide gap.
    let mut page = GrayImage::from_pixel(200, 40, image::Luma([255]));
    for x in (10..30).chain(36..56).chain(100..120).chain(126..146) {
        for y in 10..30 {
            page.put_pixel(x, y, image::Luma([0]));
        }
    }
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: page.clone(),
        rows: 5..35,
        x0: 0.0,
        scale: 1.0,
    };
    let text = |chars: &[(char, usize, usize)], gaps: &[(f32, f32)]| -> Vec<String> {
        let words = line_words(&page, [0.0, 5.0, 200.0, 35.0], &pic, (chars, &[]), gaps);
        words.into_iter().map(|w| w.text).collect()
    };
    let narrow = [(33.0, 6.0), (123.0, 6.0)];
    let both = [(33.0, 6.0), (78.0, 44.0), (123.0, 6.0)];
    let close = [('中', 2, 2), ('国', 5, 5), ('文', 13, 13), ('字', 16, 16)];
    assert_eq!(text(&close, &narrow), ["中国文字"]);
    assert_eq!(text(&close, &both), ["中国", "文字"]);
    // A space read between two of them parts them only where the gap is wide.
    let spaced = [
        ('中', 2, 2),
        (' ', 3, 3),
        ('国', 5, 5),
        (' ', 9, 9),
        ('文', 13, 13),
        ('字', 16, 16),
    ];
    assert_eq!(text(&spaced, &narrow), ["中国文字"]);
    assert_eq!(text(&spaced, &both), ["中国", "文字"]);
    // Beside a word in Latin letters, a space read parts them; a narrow gap doesn't.
    let mixed = [('P', 2, 2), ('D', 3, 3), ('F', 4, 4), ('文', 13, 13)];
    assert_eq!(text(&mixed, &[(60.0, 6.0)]), ["PDF文"]);
    let mixed = [('P', 2, 2), ('D', 3, 3), (' ', 9, 9), ('文', 13, 13)];
    assert_eq!(text(&mixed, &[]), ["PD", "文"]);
    // Korean is written with spaces: its gaps part words as Latin letters' do.
    let korean = [('한', 2, 2), ('국', 5, 5), ('어', 13, 13)];
    assert_eq!(text(&korean, &[(78.0, 44.0)]), ["한국", "어"]);
}

/// Korean sets its middle dots between words without spaces, as in 3·1 or 정치·경제, but
/// about a space from each: the gap beside one parted the words. Greek's ano teleia, the
/// same character after NFC, takes a space after it.
#[test]
fn korean_middle_dots_part_no_words() {
    let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
    for x in (10..54).chain(66..100) {
        for y in 10..30 {
            page.put_pixel(x, y, image::Luma([0]));
        }
    }
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: page.clone(),
        rows: 5..35,
        x0: 0.0,
        scale: 1.0,
    };
    let text = |chars: &[(char, usize, usize)]| -> Vec<String> {
        let read = (chars, &[][..]);
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, read, &[(60.0, 12.0)]);
        words.into_iter().map(|w| w.text).collect()
    };
    let korean = [
        ('정', 2, 2),
        ('치', 4, 4),
        ('·', 6, 6),
        ('경', 9, 9),
        ('제', 11, 11),
    ];
    assert_eq!(text(&korean), ["정치·경제"]);
    let digits = [('3', 2, 2), ('·', 6, 6), ('1', 9, 9), ('운', 11, 11)];
    assert_eq!(text(&digits), ["3·1운"]);
    let greek = [
        ('λ', 2, 2),
        ('ο', 4, 4),
        ('·', 6, 6),
        ('κ', 9, 9),
        ('α', 11, 11),
    ];
    assert_eq!(text(&greek), ["λο·", "κα"]);
}

/// Monospaced print sets a hyphen nearly a space from a narrow letter or figure beside it,
/// as 1: the gap beside one read between letters or digits parted them, a date's
/// 2026-02-11 read 2026-02 -11.
#[test]
fn hyphens_between_letters_part_no_words() {
    let mut page = GrayImage::from_pixel(120, 40, image::Luma([255]));
    for x in (10..54).chain(66..100) {
        for y in 10..30 {
            page.put_pixel(x, y, image::Luma([0]));
        }
    }
    let pic = LinePicture {
        image: GrayImage::new(1, 1),
        crop: page.clone(),
        rows: 5..35,
        x0: 0.0,
        scale: 1.0,
    };
    let text = |chars: &[(char, usize, usize)]| -> Vec<String> {
        let read = (chars, &[][..]);
        let words = line_words(&page, [0.0, 5.0, 120.0, 35.0], &pic, read, &[(60.0, 12.0)]);
        words.into_iter().map(|w| w.text).collect()
    };
    let before = [('0', 2, 2), ('2', 6, 6), ('-', 9, 9), ('1', 11, 11)];
    assert_eq!(text(&before), ["02-1"]);
    let after = [('2', 2, 2), ('-', 6, 6), ('1', 9, 9), ('1', 11, 11)];
    assert_eq!(text(&after), ["2-11"]);
    let none = [('0', 2, 2), ('2', 6, 6), ('1', 9, 9), ('1', 11, 11)];
    assert_eq!(text(&none), ["02", "11"]);
}

/// Each language reads Latin letters and its own script's, and no other: a Latin letter
/// isn't read as the Greek or Cyrillic one that looks the same, nor Korean text as
/// Chinese characters; and characters few fonts have aren't read at all. Numbers in
/// circles, as Korean laws number their paragraphs, are read in the languages whose fonts
/// have them: they were read as plain numbers. Arabic letters are read where a font has
/// them (here Limare Arabic Test), but not the forms they take joined, which the model
/// has a few of.
#[test]
fn each_language_reads_its_own_letters() {
    use OcrLanguage::{Arabic, Chinese, Cyrillic, Greek, Japanese, Korean};
    arabic_font();
    let cases: [(char, &[OcrLanguage]); 22] = [
        ('é', &OcrLanguage::ALL),
        ('ł', &OcrLanguage::ALL),
        ('€', &OcrLanguage::ALL),
        ('Ж', &[Cyrillic]),
        ('λ', &[Greek]),
        // Coptic, in the Greek block.
        ('Ϣ', &[]),
        ('中', &[Chinese, Japanese]),
        ('。', &[Chinese, Japanese]),
        ('あ', &[Japanese]),
        ('ｱ', &[Japanese]),
        ('한', &[Korean]),
        ('ㄱ', &[Korean]),
        ('①', &[Chinese, Japanese, Korean]),
        ('⑳', &[Chinese, Japanese, Korean]),
        ('㉑', &[]),
        // Old Korean letters, and a Chinese character beyond the most used.
        ('\u{1100}', &[]),
        ('\u{20000}', &[]),
        ('ب', &[Arabic]),
        // A harakah, and a digit as Arabic writes it.
        ('\u{64E}', &[Arabic]),
        ('٣', &[Arabic]),
        // Peh joined on both sides, a presentation form.
        ('\u{FB59}', &[]),
        ('א', &[]),
    ];
    for (c, want) in cases {
        let read: Vec<OcrLanguage> = (OcrLanguage::ALL.into_iter())
            .filter(|&l| readable(c, l))
            .collect();
        assert_eq!(read, want, "{c} U+{:04X}", c as u32);
    }
}

/// Chinese, Japanese, Korean and Arabic are refused before a page is read when no font
/// has them, with one to install; the others are written in the fonts built in.
#[test]
fn chinese_japanese_korean_and_arabic_need_an_installed_font() {
    let refused = |l| check_fonts(l, |_| false).unwrap_err().to_string();
    assert_eq!(
        refused(OcrLanguage::Korean),
        "No font on this computer has \"한\": recognising Korean needs a font for it, \
             such as Noto Sans CJK KR"
    );
    assert_eq!(
        refused(OcrLanguage::Chinese),
        "No font on this computer has \"国\": recognising Chinese needs a font for it, \
             such as Noto Sans CJK SC"
    );
    assert!(refused(OcrLanguage::Japanese).contains("has \"あ\""));
    let kana = check_fonts(OcrLanguage::Japanese, |c| c == 'あ')
        .unwrap_err()
        .to_string();
    assert!(kana.contains("has \"日\""), "{kana}");
    assert!(check_fonts(OcrLanguage::Japanese, |c| matches!(c, 'あ' | '日')).is_ok());
    assert_eq!(
        refused(OcrLanguage::Arabic),
        "No font on this computer has \"ب\": recognising Arabic needs a font for it, such \
             as Noto Sans Arabic"
    );
    assert!(check_fonts(OcrLanguage::Arabic, |c| c == 'ب').is_ok());
    use OcrLanguage::{Cyrillic, Greek, Latin};
    for l in [Latin, Cyrillic, Greek] {
        assert!(check_fonts(l, |_| false).is_ok(), "{}", l.key());
    }
}

/// A language read with a file that hasn't been added says where to download it.
#[test]
fn a_language_file_not_added_is_asked_for() {
    let none = format!("limarepdf-ocr-languages-none-{}", std::process::id());
    let files = LanguageFiles::new(std::env::temp_dir().join(none));
    for l in OcrLanguage::ALL.into_iter().filter(|l| l.file().is_some()) {
        let e = format!("{:#}", Ocr::for_language(l, &files).err().unwrap());
        assert!(e.contains(l.file().unwrap().url), "{e}");
    }
}

/// A page's letters show how it lies: its lines level, sloping or running down it. A
/// few letters show nothing.
#[test]
fn letters_show_how_a_page_lies() {
    // Lines 60 pixels apart of up to 30 letters 12 by 20, dropping `t` per pixel across.
    let page = |t: f32, letters: u32| {
        let mut img = GrayImage::from_pixel(800, 500, image::Luma([255]));
        for i in 0..letters {
            let x0 = 40 + 18 * (i % 30);
            let top = 60 + 60 * (i / 30) + (t * x0 as f32).round() as u32;
            for y in top..top + 20 {
                for x in x0..x0 + 12 {
                    img.put_pixel(x, y, image::Luma([0]));
                }
            }
        }
        img
    };
    let lies = |mut g: GrayImage| {
        let comps = ink_groups(&mut g);
        lie(&g, &comps)
    };
    assert_eq!(lies(page(0.0, 180)), Some((false, 0.0)));
    let (down, slope) = lies(page(0.05, 180)).unwrap();
    assert!(!down && (slope - 0.05f32.atan()).abs() < 0.002, "{slope}");
    assert_eq!(lies(imageops::rotate90(&page(0.0, 180))), Some((true, 0.0)));
    assert_eq!(lies(page(0.0, 12)), None);
    // Turned any way round, the same slope: a quarter turn keeps its sign, as does a half.
    for t in [0.012, 0.015, 0.018, 0.021, 0.024, 0.027, 0.03] {
        let upright = page(t, 180);
        let got = [
            lies(upright.clone()),
            lies(imageops::rotate90(&upright)),
            lies(imageops::rotate180(&upright)),
            lies(imageops::rotate270(&upright)),
        ];
        let slope = got[0].unwrap().1;
        let want = [false, true, false, true].map(|down| Some((down, slope)));
        assert_eq!(got, want, "{t}");
    }
}

/// A page is measured on its letters, not on specks that outnumber them. A level notice in
/// Japanese, most of its groups of ink specks and pieces of its characters a fifth their
/// size, was measured on those and straightened 1.5°, and a third of it was misread (#348).
#[test]
fn a_page_lies_as_its_letters_not_its_specks() {
    // Three level lines of 15 letters, outlines 40 pixels square; between them and below,
    // four rows of 60 specks, crosses 5 pixels across, sloping 2°.
    let mut img = GrayImage::from_pixel(800, 500, image::Luma([255]));
    let mut ink = |x: u32, y: u32| img.put_pixel(x, y, image::Luma([0]));
    for (line, i) in (0..3).flat_map(|l| (0..15).map(move |i| (l, i))) {
        let (x0, y0) = (40 + 50 * i, 60 + 100 * line);
        for (d, s) in (0..40).flat_map(|d| (0..4).map(move |s| (d, s))) {
            ink(x0 + d, y0 + s);
            ink(x0 + d, y0 + 36 + s);
            ink(x0 + s, y0 + d);
            ink(x0 + 36 + s, y0 + d);
        }
    }
    for (row, i) in (0..4).flat_map(|r| (0..60).map(move |i| (r, i))) {
        let x = 20 + 12 * i;
        let y = 110 + 100 * row + (0.035 * x as f32).round() as u32;
        for d in 0..5 {
            ink(x + d, y + 2);
            ink(x + 2, y + d);
        }
    }
    let comps = ink_groups(&mut img);
    assert_eq!(lie(&img, &comps), Some((false, 0.0)));
}

/// A page is turned round when the model is surer of its widest lines that way, counting
/// only those it is fairly sure of one way or the other, if it is of any. A certificate's
/// border, read turned round as ten letters at 0.37, outweighed its heading, read at 0.85
/// as it was, and the page was read upside down. A fax's two lines read at 0.83 and 0.93
/// turned round were outweighed by four read at about 0.5 either way, and it was read
/// upside down.
#[test]
fn pages_are_turned_round_for_their_lines_not_their_borders() {
    // So many letters read in each picture, so surely, as it is and turned round.
    let turned = |pictures: &[(usize, f32, usize, f32)]| {
        let read = |n, sure| (vec![('M', 0, 0); n], sure, Vec::new());
        let as_is: Vec<Read> = (pictures.iter()).map(|p| read(p.0, p.1)).collect();
        let round: Vec<Read> = (pictures.iter()).map(|p| read(p.2, p.3)).collect();
        turned_round(&as_is, &round)
    };
    // A certificate: a border, four more read as nothing, and its heading.
    let none = (0, 0.0, 0, 0.0);
    assert!(!turned(&[
        (0, 0.0, 10, 0.371),
        none,
        none,
        none,
        none,
        (30, 0.852, 25, 0.683),
    ]));
    // A fax on its side, turned the wrong way first: four lines read unsure, and two.
    assert!(turned(&[
        (0, 0.561, 64, 0.549),
        (0, 0.475, 7, 0.479),
        (4, 0.694, 14, 0.829),
        (0, 0.46, 3, 0.432),
        (0, 0.0, 0, 0.384),
        (2, 0.727, 78, 0.929),
    ]));
    // A scan whose widest lines it is sure of none of: those unsure lines still tell.
    assert!(turned(&[
        (0, 0.0, 20, 0.52),
        (2, 0.45, 3, 0.55),
        (1, 0.15, 0, 0.0),
        none,
    ]));
}

/// Grey fine print in rows under the page's letters is painted out with the paper's grey,
/// the letters kept, and a heading in its grey. A band of it below them, as small grey
/// print, stays, and so do rows of it beside each line alone, the space between the lines
/// blank, as small print between larger shows on a fax (#335).
#[test]
fn fine_print_under_the_letters_is_painted_out() {
    // A heading of ten grey letters 12 by 20, and lines `pitch` pixels apart of 30 black
    // ones, from 60 down to 400, over rows at `rows` of grey letters 3 by 4.
    let page = |rows: &[u32], pitch: usize| {
        let mut img = GrayImage::from_pixel(800, 500, image::Luma([250]));
        let mut grey = |x0: u32, y0: u32, x1: u32, y1: u32| {
            for (x, y) in (x0..x1).flat_map(|x| (y0..y1).map(move |y| (x, y))) {
                img.put_pixel(x, y, image::Luma([150]));
            }
        };
        for x in (40..220).step_by(18) {
            grey(x, 10, x + 12, 30);
        }
        for &y in rows {
            for x in (4..796).step_by(5) {
                grey(x, y, x + 3, y + 4);
            }
        }
        for y in (60..400).step_by(pitch) {
            for x in (40..580).step_by(18) {
                ink(&mut img, x, y, x + 12, y + 20);
            }
        }
        img
    };
    let cleaned = |mut g: GrayImage| {
        let mut bits = binarise(&g);
        let comps = components(&bits, &g);
        let found = without_fine_print(&mut g, &mut bits, &comps, &mut Vec::new());
        (found, g)
    };
    let rows = |r: std::ops::Range<u32>| r.step_by(6).collect::<Vec<_>>();
    let (found, g) = cleaned(page(&rows(40..400), 80));
    assert!(found);
    let count = |v: u8| g.pixels().filter(|p| p.0[0] == v).count();
    assert_eq!(count(0), 5 * 30 * 12 * 20);
    assert_eq!(count(150), 10 * 12 * 20);
    assert_eq!(count(0) + count(150) + count(250), 800 * 500);
    let band = page(&rows(420..480), 80);
    assert_eq!(cleaned(band.clone()), (false, band));
    let beside = page(&[50, 84, 170, 204, 290, 324], 120);
    assert_eq!(cleaned(beside.clone()), (false, beside));
}

/// Five lines of 30 letters, 80 pixels apart from 60 down, on paper of 250, 1000 pixels
/// wide: a box round a line is less than the page's width ([`in_letter`]).
fn lettered() -> GrayImage {
    let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
    for (x, y, p) in img.enumerate_pixels_mut() {
        if in_letter(x, y) {
            *p = image::Luma([0]);
        }
    }
    img
}

/// Whether `x`, `y` is on a letter of [`lettered`]: rings 12 by 20, 18 pixels apart from
/// 40 across, their strokes 3 pixels wide and 4 high. Solid, they were no letters to
/// [`letter_height`] beside a box's border.
fn in_letter(x: u32, y: u32) -> bool {
    let top = (60..400).step_by(80).find(|&t| (t..t + 20).contains(&y));
    let (Some(top), true) = (top, (40..580).contains(&x)) else {
        return false;
    };
    let (across, down) = ((x - 40) % 18, y - top);
    let hole = (3..9).contains(&across) && (4..16).contains(&down);
    across < 12 && !hole
}

/// The outline of the box from `x0`, `y0` to before `x1`, `y1`, `t` pixels wide.
fn outline(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], t: u32) {
    ink(img, x0, y0, x1, y0 + t);
    ink(img, x0, y1 - t, x1, y1);
    ink(img, x0, y0, x0 + t, y1);
    ink(img, x1 - t, y0, x1, y1);
}

/// `g` with [`rules_painted_out`] run on it, and whether it found any.
fn without_rules_on(mut g: GrayImage) -> (bool, GrayImage) {
    let found = rules_painted_out(&mut g);
    (found, g)
}

/// [`outline`] turned `a` radians clockwise about its top left corner, as on a page tilted
/// a little.
fn turned_outline(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], t: u32, a: f32) {
    let (s, c) = a.sin_cos();
    let (w, h) = ((x1 - x0) as f32, (y1 - y0) as f32);
    let mut dot = |u: f32, v: f32| {
        let (x, y) = (x0 as f32 + u * c - v * s, y0 as f32 + u * s + v * c);
        img.put_pixel(x.round() as u32, y.round() as u32, image::Luma([0]));
    };
    let t = t as f32;
    let steps = |n: f32| (0..(2.0 * n) as u32).map(|i| i as f32 / 2.0);
    for (u, v) in steps(w).flat_map(|u| steps(t).map(move |v| (u, v))) {
        dot(u, v);
        dot(u, h - 1.0 - v);
    }
    for (u, v) in steps(t).flat_map(|u| steps(h).map(move |v| (u, v))) {
        dot(u, v);
        dot(w - 1.0 - u, v);
    }
}

/// A box's border round a line, 14 pixels from it, and a table's grid round another, its
/// cells parted between letters, are painted out with the paper's grey, and the letters
/// kept; so is a box turned 0.8°, its sides short of its corners and stepping, and one
/// touched by a word, its letters joined by the blur of a copy, the first's tail reaching
/// the border: the word stays, but for the two rows of its tail nearest the rule.
#[test]
fn rules_round_print_are_painted_out() {
    let mut img = lettered();
    outline(&mut img, [30, 46, 584, 94], 2);
    turned_outline(&mut img, [30, 124, 584, 176], 2, 0.8f32.to_radians());
    outline(&mut img, [30, 206, 584, 254], 3);
    ink(&mut img, 198, 206, 200, 254);
    ink(&mut img, 396, 206, 398, 254);
    outline(&mut img, [30, 366, 584, 414], 2);
    ink(&mut img, 40, 400, 52, 413);
    ink(&mut img, 52, 384, 58, 386);
    ink(&mut img, 70, 394, 76, 396);
    let (found, g) = without_rules_on(img);
    assert!(found);
    let letter = in_letter;
    let join = |x: u32, y: u32| {
        ((52..58).contains(&x) && (384..386).contains(&y))
            || ((70..76).contains(&x) && (394..396).contains(&y))
    };
    // The tail, and the rule where it runs into it: a stroke's width of it a little longer.
    let tail = |x: u32, y: u32| (40..52).contains(&x) && (400..414).contains(&y);
    let ink = |x: u32, y: u32| g.get_pixel(x, y).0[0] == 0;
    let whole = |of: &dyn Fn(u32, u32) -> bool| {
        let at = (0..1000).flat_map(|x| (0..500).map(move |y| (x, y)));
        at.filter(|&(x, y)| of(x, y)).all(|(x, y)| ink(x, y))
    };
    assert!(whole(&letter) && whole(&join), "letters or joins painted");
    let tail_kept = (40..52).flat_map(|x| (400..410).map(move |y| (x, y)));
    assert!(
        tail_kept.filter(|&(x, y)| ink(x, y)).count() >= 8 * 10,
        "the tail painted"
    );
    let left: Vec<(u32, u32)> = (g.enumerate_pixels())
        .filter(|&(x, y, p)| p.0[0] < 250 && !(letter(x, y) || join(x, y) || tail(x, y)))
        .map(|(x, y, _)| (x, y))
        .collect();
    assert_eq!(left, [], "ink left of the rules");
}

/// Not rules round print: a wide heading's letter, as an E; a filled box; a box open at its
/// top; a square character's outline a letter high, as 口; and a border wider than half a
/// letter height, as a heavy frame or a scanner's edge. Nor, left to finding words, a box
/// round a line most of the page wide, or one nearly empty.
#[test]
fn letters_and_shapes_are_no_rules_round_print() {
    let shapes: [&dyn Fn(&mut GrayImage); 7] = [
        &|img| {
            ink(img, 100, 410, 108, 490);
            for y in [410, 446, 482] {
                ink(img, 100, y, 170, y + 8);
            }
        },
        &|img| ink(img, 100, 410, 180, 460),
        &|img| {
            ink(img, 100, 410, 102, 460);
            ink(img, 100, 458, 300, 460);
            ink(img, 298, 410, 300, 460);
        },
        &|img| outline(img, [100, 420, 120, 440], 2),
        &|img| outline(img, [16, 46, 598, 106], 12),
        &|img| outline(img, [30, 46, 640, 94], 2),
        &|img| outline(img, [30, 46, 584, 116], 1),
    ];
    for (i, shape) in shapes.iter().enumerate() {
        let mut img = lettered();
        shape(&mut img);
        assert_eq!(without_rules_on(img.clone()), (false, img), "shape {i}");
    }
}

/// The box from `x0`, `y0` to before `x1`, `y1` in grey `v`.
fn grey_box(img: &mut GrayImage, [x0, y0, x1, y1]: [u32; 4], v: u8) {
    for y in y0..y1 {
        for x in x0..x1 {
            img.put_pixel(x, y, image::Luma([v]));
        }
    }
}

/// `n` rings as [`lettered`]'s letters, 18 pixels apart from `x` across and `y` down, in
/// grey `v`.
fn rings(img: &mut GrayImage, (x, y): (u32, u32), n: u32, v: u8) {
    for k in 0..n {
        for (dx, dy) in (0..12).flat_map(|dx| (0..20).map(move |dy| (dx, dy))) {
            if !((3..9).contains(&dx) && (4..16).contains(&dy)) {
                img.put_pixel(x + 18 * k + dx, y + dy, image::Luma([v]));
            }
        }
    }
}

/// A square character 30 pixels across from `x`, `y`, divided into three cells by two by
/// strokes 3 pixels wide, as 曲 made black and white at 150 dpi is.
fn cells(img: &mut GrayImage, x: u32, y: u32) {
    grey_box(img, [x, y, x + 30, y + 30], 0);
    for (dx, dy) in [(3, 3), (12, 3), (21, 3), (3, 16), (12, 16), (21, 16)] {
        grey_box(img, [x + dx, y + dy, x + dx + 6, y + dy + 11], 250);
    }
}

/// A square character 42 pixels across from `x`, `y`, divided into three cells by two
/// strokes, a hook in each, as 四 made black and white at 150 dpi is: three fifths of it
/// dark, each cell filling three quarters of its box.
fn split(img: &mut GrayImage, x: u32, y: u32) {
    grey_box(img, [x, y, x + 42, y + 40], 0);
    for dx in [3, 16, 29] {
        grey_box(img, [x + dx, y + 5, x + dx + 10, y + 35], 250);
        grey_box(img, [x + dx + 5, y + 5, x + dx + 10, y + 19], 0);
    }
}

/// Light letters on a dark band, 20 pixels of it round them, its edge a pixel of a lighter
/// grey, and on a black one 5 pixels round them, are turned black on a tint, the soft edge
/// kept; the paper and the black letters beside them are left as they are.
#[test]
fn light_letters_on_a_dark_band_are_turned_dark() {
    let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
    let (wide, tight) = ([20, 40, 600, 100], [20, 295, 600, 325]);
    grey_box(&mut img, wide, 230);
    grey_box(&mut img, [21, 41, 599, 99], 54);
    rings(&mut img, (40, 60), 30, 250);
    rings(&mut img, (40, 200), 30, 0);
    grey_box(&mut img, tight, 15);
    rings(&mut img, (40, 300), 30, 250);
    let before = img.clone();
    assert!(light_on_dark(&mut img));
    let inside =
        |[x0, y0, x1, y1]: [u32; 4], x: u32, y: u32| (x0..x1).contains(&x) && (y0..y1).contains(&y);
    for (x, y, p) in img.enumerate_pixels() {
        let was = before.get_pixel(x, y)[0];
        let edge = inside(wide, x, y) && !inside([21, 41, 599, 99], x, y);
        let want = match was {
            _ if edge => 230,
            250 if inside(wide, x, y) || inside(tight, x, y) => 0,
            54 | 15 => TURNED_GROUND,
            v => v,
        };
        assert_eq!(p[0], want, "at {x}, {y}, {was} before");
    }
}

/// A band 60 pixels tall across most of the page, tilted 1°, the paper past its edges a
/// fifth of its box: its letters are turned black and the rest of it the tint, and the
/// paper past its edges is left as it is.
#[test]
fn a_tilted_band_is_turned_and_the_paper_past_it_kept() {
    let drop = 1f32.to_radians().tan();
    let top = |x: u32| 40.0 + drop * x as f32;
    let on_band =
        |x: u32, y: u32| (20..980).contains(&x) && (0.0..60.0).contains(&(y as f32 - top(x)));
    let mut img = GrayImage::from_pixel(1000, 500, image::Luma([250]));
    for (x, y, p) in img.enumerate_pixels_mut() {
        if on_band(x, y) {
            *p = image::Luma([54]);
        }
    }
    for x in (40..940).step_by(18) {
        rings(&mut img, (x, top(x + 6).round() as u32 + 20), 1, 250);
    }
    let before = img.clone();
    assert!(light_on_dark(&mut img));
    for (x, y, p) in img.enumerate_pixels() {
        let inner = (22..978).contains(&x) && (2.0..58.0).contains(&(y as f32 - top(x)));
        let want = match before.get_pixel(x, y)[0] {
            250 if !on_band(x, y) => 250,
            250 => 0,
            _ if inner => TURNED_GROUND,
            _ => continue,
        };
        assert_eq!(p[0], want, "at {x}, {y}");
    }
}

/// Not light letters on a dark band: a filled box; a heavy frame round a line; dark letters
/// on a mid-grey band; two light letters alone on a dark one; light letters on a dark ground
/// that isn't flat, as a photo's, or only a little darker than them; square characters
/// divided into cells ([`cells`]), one alone and eleven in a row touching (the run's
/// optimised Chinese sheets lost 四, 由 and 曲 to the band test before it asked for letters'
/// shapes: the one alone failed there); one divided into three cells with a hook in each
/// ([`split`]; they still lost 四 and 围 before a band had to be mostly dark between its
/// edges: it failed there). Nor black letters on paper, [`lettered`]'s.
#[test]
fn dark_shapes_without_light_letters_on_them_are_not_turned() {
    let at = [620, 40, 980, 120];
    let shapes: [&dyn Fn(&mut GrayImage); 10] = [
        &|_| {},
        &|img| grey_box(img, at, 0),
        &|img| outline(img, [620, 40, 980, 140], 12),
        &|img| {
            grey_box(img, at, 110);
            rings(img, (640, 70), 18, 0);
        },
        &|img| {
            grey_box(img, at, 54);
            rings(img, (640, 70), 2, 250);
        },
        &|img| {
            for (x, y, p) in img.enumerate_pixels_mut() {
                if (620..980).contains(&x) && (40..120).contains(&y) {
                    *p = image::Luma([10 + ((x - 620) * 100 / 360) as u8]);
                }
            }
            rings(img, (640, 70), 18, 250);
        },
        &|img| {
            grey_box(img, at, 54);
            rings(img, (640, 70), 18, 140);
        },
        &|img| cells(img, 640, 60),
        &|img| (0..11).for_each(|k| cells(img, 640 + 30 * k, 60)),
        &|img| split(img, 640, 60),
    ];
    for (i, shape) in shapes.iter().enumerate() {
        let mut img = lettered();
        shape(&mut img);
        let mut turned = img.clone();
        assert!(!light_on_dark(&mut turned), "shape {i}");
        assert!(turned == img, "shape {i} changed");
    }
}

/// A point of a picture goes where turning the picture a quarter at a time takes it.
#[test]
fn quarter_turns_follow_the_picture() {
    let mut img = GrayImage::from_pixel(4, 3, image::Luma([255]));
    img.put_pixel(1, 0, image::Luma([0]));
    let turned = [
        img.clone(),
        imageops::rotate90(&img),
        imageops::rotate180(&img),
        imageops::rotate270(&img),
    ];
    for (turns, t) in turned.iter().enumerate() {
        let (x, y) = mx::apply(quarter_turns(turns as u8, 4, 3), 1.5, 0.5);
        assert_eq!(t.get_pixel(x as u32, y as u32).0[0], 0, "{turns}");
    }
}

/// A line of a page tilted a little is read straightened, its neighbours left out: a
/// picture of its box was as tall as its drop across the page, its letters small. Its
/// words' boxes run level along it.
#[test]
fn tilted_lines_are_straightened() {
    let mut page = GrayImage::from_pixel(400, 300, image::Luma([255]));
    for x in 0..400 {
        let top = 100.0 + 0.05 * x as f32;
        for y in top.ceil() as u32..(top + 40.0).floor() as u32 {
            page.put_pixel(x, y, image::Luma([0]));
        }
    }
    let b = [0.0, 100.0, 400.0, 160.0];
    let pic = LinePicture::new(&page, b, 0.05, LINE_MIN * 10.0, 1.0);
    let (h, middle) = (pic.crop.height(), (pic.rows.start + pic.rows.end) / 2);
    assert_eq!((pic.x0, h, pic.rows.clone()), (-4.0, 48, 4..44));
    // The page's columns 10 to 390.
    for x in 14..394 {
        let at = |y| pic.crop.get_pixel(x, y).0[0];
        assert!(
            at(middle) < 50 && at(0) > 200 && at(h - 1) > 200,
            "column {x}"
        );
    }
    // Its top, 100 + 0.05 x down the page at x, sheared level, from its words' boxes.
    let words = [[0.0, 100.0, 200.0, 150.0], [200.0, 110.0, 400.0, 160.0]];
    let (level, want) = (level_box(&words, 0.05), [0.0, 100.0, 400.0, 140.0]);
    let near = level.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3);
    assert!(near, "{level:?}");
}

/// A blank page given `lines` as its text layer, as if recognised: words 8 points a
/// letter, lines 14 points high.
fn layered(lines: &[&str]) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 400.0, 200.0).unwrap();
    let lines: Vec<OcrLine> = (lines.iter().enumerate())
        .map(|(i, l)| {
            let top = 20.0 + 30.0 * i as f32;
            let mut x = 20.0;
            let words = (l.split(' '))
                .map(|w| {
                    let wide = 8.0 * w.chars().count() as f32;
                    let bbox = [x, top, x + wide, top + 14.0];
                    x += wide + 6.0;
                    OcrWord {
                        text: w.into(),
                        bbox,
                        sure: Vec::new(),
                    }
                })
                .collect();
            OcrLine { words }
        })
        .collect();
    let page = p.page_ids()[0];
    p.add_text_layers(&[(page, &lines, 1.0, mx::ID)]).unwrap();
    p
}

/// The base fonts of page 1.
fn base_fonts(p: &Pdf) -> Vec<String> {
    let fonts = p.doc.get_page_fonts(p.page_ids()[0]).unwrap();
    (fonts.values())
        .map(|f| String::from_utf8_lossy(f.get(b"BaseFont").unwrap().as_name().unwrap()).into())
        .collect()
}

/// Letters beyond Western European are written, in Liberation Sans embedded: the layer
/// was written in WinAnsi, which has no ł, ř or ő, so they read as "?".
#[test]
fn letters_beyond_western_european_are_written() {
    let lines = [
        "Zażółć gęślą jaźń",
        "Příliš žluťoučký kůň",
        "Árvíztűrő tükörfúrógép",
        "„Cytat” – koniec",
    ];
    let p = layered(&lines);
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read, lines, "{text}");
    let fonts = base_fonts(&p);
    assert!(
        fonts.iter().all(|f| f.ends_with("+LiberationSans")),
        "{fonts:?}"
    );
}

/// Words whose boxes touch are written a space apart: without a gap between them,
/// they read back as one word.
#[test]
fn words_whose_boxes_touch_are_written_apart() {
    let mut p = Pdf::new();
    p.insert_blank(0, 400.0, 200.0).unwrap();
    let word = |text: &str, x0, x1| OcrWord {
        text: text.into(),
        bbox: [x0, 20.0, x1, 34.0],
        sure: Vec::new(),
    };
    let words = vec![word("Saturday,", 20.0, 92.0), word("April", 92.0, 132.0)];
    let page = p.page_ids()[0];
    p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
        .unwrap();
    let first = p.find_text_matches(0, "Saturday,").unwrap();
    let second = p.find_text_matches(0, "April").unwrap();
    let (end, start) = (first[0][0][2], second[0][0][0]);
    // A quarter of the size, 14 / 1.15 points.
    assert!(
        (start - 92.0).abs() < 0.1 && start - end > 3.0,
        "{end} to {start}"
    );
}

/// Western European text is written in Helvetica itself, embedding nothing.
#[test]
fn western_european_text_is_written_in_helvetica() {
    let lines = ["Le café ouvre à huit heures", "“Quoted” – done"];
    let p = layered(&lines);
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read, lines, "{text}");
    assert_eq!(base_fonts(&p), ["Helvetica"]);
}

/// Greek and Cyrillic are written in Liberation Sans embedded, and read back as written.
#[test]
fn greek_and_cyrillic_are_written_in_liberation_sans() {
    let lines = [
        "Ελληνικά γράμματα, όχι λατινικά",
        "Кириллица и текст: Їжак, ґанок",
    ];
    let p = layered(&lines);
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read, lines, "{text}");
    let fonts = base_fonts(&p);
    assert!(
        fonts.iter().all(|f| f.ends_with("+LiberationSans")),
        "{fonts:?}"
    );
}

/// Chinese, Japanese and Korean are written in an installed font that has them, Limare
/// Han Test where nothing else is installed (the spaces between words in Liberation
/// Sans), and read back and found as written: no space inside a word.
#[test]
fn chinese_japanese_and_korean_are_written_in_installed_fonts() {
    static ADDED: std::sync::Once = std::sync::Once::new();
    ADDED.call_once(|| {
        let han = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/fonts/LimareHanTest.ttf"
        );
        crate::add_font_files(&[std::path::Path::new(han)]);
    });
    let lines = ["漢字中文 日本語", "あいう 国", "한국어"];
    let p = layered(&lines);
    let text = p.page_text(0);
    let read: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(read, lines, "{text}");
    for word in ["漢字中文", "日本語", "한국어"] {
        assert_eq!(p.find_text_matches(0, word).unwrap().len(), 1, "{word}");
    }
    let fonts = base_fonts(&p);
    let installed = |f: &String| f.contains('+') && !f.ends_with("+LiberationSans");
    assert!(fonts.iter().any(installed), "{fonts:?}");
}

/// Limare Arabic Test, which has the Arabic letters, as an installed font: the font
/// recognised Arabic is written in where nothing else is installed.
fn arabic_font() {
    static ADDED: std::sync::Once = std::sync::Once::new();
    ADDED.call_once(|| {
        let arabic = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/data/fonts/LimareArabicTest.ttf"
        );
        crate::add_font_files(&[std::path::Path::new(arabic)]);
    });
}

/// Arabic is written in an installed font that has it, Limare Arabic Test where nothing
/// else is installed, the letters unshaped as no one sees them, and read back and found
/// as OCR read it: "يحتوي الكتاب على 217 صفحة" (the book has 217 pages), its words in
/// reading order, from the right.
#[test]
fn arabic_is_written_in_an_installed_font() {
    arabic_font();
    let read = ["يحتوي", "الكتاب", "على", "217", "صفحة"];
    let words = (read.iter().enumerate())
        .map(|(i, t)| {
            let right = 380.0 - 60.0 * i as f32;
            OcrWord {
                text: t.to_string(),
                bbox: [right - 50.0, 20.0, right, 34.0],
                sure: Vec::new(),
            }
        })
        .collect();
    let mut p = Pdf::new();
    p.insert_blank(0, 400.0, 200.0).unwrap();
    let page = p.page_ids()[0];
    p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
        .unwrap();
    let text = p.page_text(0);
    assert_eq!(text.trim(), read.join(" "), "{text}");
    for word in read {
        assert_eq!(p.find_text_matches(0, word).unwrap().len(), 1, "{word}");
    }
    let fonts = base_fonts(&p);
    let installed = |f: &String| f.contains('+') && !f.ends_with("+LiberationSans");
    assert!(fonts.iter().any(installed), "{fonts:?}");
}

/// Poppler reads recognised Arabic as LimarePDF does, its words in reading order, from the
/// right: "تأسست الجمعية في عام 1948" (the society was founded in 1948). It marks where
/// the direction changes too (U+202A to U+202C), which aren't compared.
/// `cargo test -p limarepdf-core --lib ocr -- --ignored cross_check`.
#[test]
#[ignore]
fn cross_check_arabic_text_layer_with_poppler() {
    arabic_font();
    let read = ["تأسست", "الجمعية", "في", "عام", "1948"];
    let words = (read.iter().enumerate())
        .map(|(i, t)| {
            let right = 380.0 - 70.0 * i as f32;
            OcrWord {
                text: t.to_string(),
                bbox: [right - 60.0, 20.0, right, 34.0],
                sure: Vec::new(),
            }
        })
        .collect();
    let mut p = Pdf::new();
    p.insert_blank(0, 400.0, 200.0).unwrap();
    let page = p.page_ids()[0];
    p.add_text_layers(&[(page, &[OcrLine { words }], 1.0, mx::ID)])
        .unwrap();
    let bytes = p.to_bytes().unwrap();
    let (poppler, _) = crate::embed::tests::tool("pdftotext", &["{}", "-"], &bytes);
    let marks = '\u{202A}'..='\u{202C}';
    let text: String = poppler.chars().filter(|c| !marks.contains(c)).collect();
    assert_eq!(text.trim(), read.join(" "), "{poppler}");
}

/// Words `texts` across a line, left to right, 10 pixels apart.
fn across(texts: &[&str]) -> Vec<OcrWord> {
    (texts.iter().enumerate())
        .map(|(i, t)| OcrWord {
            text: t.to_string(),
            bbox: [60.0 * i as f32, 0.0, 60.0 * i as f32 + 50.0, 14.0],
            sure: Vec::new(),
        })
        .collect()
}

/// "كتاب (جديد) عن PDF 2026" (a new book about PDF, 2026) as it shows and OCR reads it,
/// left to right, reads right to left: the Latin word and the number left to right, the
/// brackets drawn mirrored read the right way round. Written, each word shows as read,
/// its brackets the characters read.
#[test]
fn a_line_written_right_to_left_reads_from_the_right() {
    let read = in_reading_order(across(&["PDF", "2026", "نع", "(ديدج)", "باتك"]));
    let texts: Vec<&str> = read.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["كتاب", "(جديد)", "عن", "PDF", "2026"]);
    let lefts: Vec<f32> = read.iter().map(|w| w.bbox[0]).collect();
    assert_eq!(lefts, [240.0, 180.0, 120.0, 0.0, 60.0]);
    let written = as_shown(&OcrLine { words: read }).expect("written as it shows");
    let texts: Vec<&str> = written.words.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["PDF", "2026", "نع", ")ديدج(", "باتك"]);
    let lefts: Vec<f32> = written.words.iter().map(|w| w.bbox[0]).collect();
    assert_eq!(lefts, [0.0, 60.0, 120.0, 180.0, 240.0]);
}

/// A line with nothing written right to left is read and written as it shows.
#[test]
fn a_line_written_left_to_right_reads_as_it_shows() {
    let read = in_reading_order(across(&["Room", "(12)", "is", "free"]));
    let texts: Vec<&str> = read.iter().map(|w| w.text.as_str()).collect();
    assert_eq!(texts, ["Room", "(12)", "is", "free"]);
    assert!(as_shown(&OcrLine { words: read }).is_none());
}
