//! Text written right to left put in the order it is read (#228). A PDF draws Arabic as it
//! shows, left to right across the page (LibreOffice does), and OCR reads it so too; a line
//! read right to left takes its words and their characters the other way round, but for
//! numbers and stretches of Latin letters in it, which still read left to right. A line
//! read left to right turns round its stretches of Arabic the same way.
//!
//! The order is the Unicode bidirectional algorithm's (UAX #9) for one level of text inside
//! another, its classes merged into a few: a number's digits, with a point, comma, colon or
//! slash between two of them, are kept together (W4); a run of the other direction starts
//! and ends at a letter of it, or at a number when written left to right inside text read
//! right to left (W7), and holds what isn't of the line's own direction between (N1).
//! Turning text from how it shows to how it is read, and back, is one function: the order
//! it gives is its own inverse, so the text a page reads is the text it was written from.

/// What a character is to the order text is read in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Of a script written right to left: Arabic, Hebrew and the rest, their marks too.
    Right,
    /// Any other letter, and the marks put on them.
    Left,
    /// A digit, Western or Arabic-Indic: numbers read left to right in every line.
    Number,
    /// What holds a number's digits together between two of them: a point, comma, colon or
    /// slash, the Arabic decimal and thousands separators and comma.
    Separator,
    /// Anything else: a space, a bracket, a sign. It goes with the text around it.
    Neutral,
}

/// Whether `c` is of a script written right to left (Hebrew, Arabic, Syriac, Thaana, N'Ko
/// and the rest), their marks and signs among them.
pub(crate) fn right_to_left(c: char) -> bool {
    matches!(
        c,
        '\u{0590}'..='\u{08FF}'
            | '\u{FB1D}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
            | '\u{10800}'..='\u{10FFF}'
            | '\u{1E800}'..='\u{1EFFF}'
    )
}

/// `c`'s class.
pub(crate) fn class(c: char) -> Class {
    match c {
        '0'..='9' | '\u{0660}'..='\u{0669}' | '\u{06F0}'..='\u{06F9}' => Class::Number,
        '.' | ',' | ':' | '/' | '\u{00A0}' | '\u{060C}' | '\u{066B}' | '\u{066C}' => {
            Class::Separator
        }
        c if right_to_left(c) => Class::Right,
        c if c.is_alphabetic() || latin_mark(c) => Class::Left,
        _ => Class::Neutral,
    }
}

/// Whether `c` is one of the marks put on Latin, Greek and Cyrillic letters, which aren't
/// letters themselves.
fn latin_mark(c: char) -> bool {
    matches!(
        c,
        '\u{0300}'..='\u{036F}'
            | '\u{1AB0}'..='\u{1AFF}'
            | '\u{1DC0}'..='\u{1DFF}'
            | '\u{20D0}'..='\u{20FF}'
            | '\u{FE20}'..='\u{FE2F}'
    )
}

/// A word's class: the direction most of its letters are written in, Left when as many go
/// each way; else Number with a digit in it, else Neutral. Never Separator.
pub(crate) fn word_class(text: &str) -> Class {
    let (mut right, mut left, mut digit) = (0, 0, false);
    for c in text.chars() {
        match class(c) {
            Class::Right => right += 1,
            Class::Left => left += 1,
            Class::Number => digit = true,
            _ => {}
        }
    }
    if right > left {
        Class::Right
    } else if left > 0 {
        Class::Left
    } else if digit {
        Class::Number
    } else {
        Class::Neutral
    }
}

/// Whether a line, or a block of lines, of words or characters of `classes` reads right to
/// left: more of them are Right than Left.
pub(crate) fn mostly_right_to_left(classes: impl IntoIterator<Item = Class>) -> bool {
    let (mut right, mut left) = (0usize, 0usize);
    for c in classes {
        match c {
            Class::Right => right += 1,
            Class::Left => left += 1,
            _ => {}
        }
    }
    right > left
}

/// The order of the characters, or words, of `classes` in a line read right to left
/// (`rtl`) or left to right, turned between the order they show in, left to right, and
/// the order they are read in, either way: indexes into `classes`, in the new order.
pub(crate) fn reorder(classes: &[Class], rtl: bool) -> Vec<usize> {
    order(classes, rtl).into_iter().map(|(i, _)| i).collect()
}

/// `text`'s characters turned between the order they show in and the order they are read
/// in ([`reorder`]), in a line read right to left when `rtl`.
pub(crate) fn reorder_chars(text: &str, rtl: bool) -> String {
    turned(text, rtl, false)
}

/// The characters OCR read, `text`, left to right as they show, in the order they are
/// read ([`reorder_chars`]), each bracket drawn right to left turned round: drawn so, a
/// bracket shows mirrored, an opening one as a closing one, and OCR reads its shape.
pub(crate) fn reorder_shapes(text: &str, rtl: bool) -> String {
    turned(text, rtl, true)
}

/// Words of `classes` ([`word_class`]) turned between the order they show in and the order
/// they are read in ([`reorder`]): two numbers a word apart are two words, not one number.
pub(crate) fn reorder_words(classes: &[Class], rtl: bool) -> Vec<usize> {
    // The words with a space between each two, as they show.
    let spaced: Vec<Class> = (classes.iter())
        .flat_map(|&c| [Class::Neutral, c])
        .skip(1)
        .collect();
    (reorder(&spaced, rtl).into_iter())
        .filter(|i| i % 2 == 0)
        .map(|i| i / 2)
        .collect()
}

/// [`reorder_chars`], or with `shapes` [`reorder_shapes`].
fn turned(text: &str, rtl: bool, shapes: bool) -> String {
    let chars: Vec<char> = text.chars().collect();
    let classes: Vec<Class> = chars.iter().map(|&c| class(c)).collect();
    (order(&classes, rtl).into_iter())
        .map(|(i, drawn_rtl)| match shapes && drawn_rtl {
            true => mirrored(chars[i]),
            false => chars[i],
        })
        .collect()
}

/// [`reorder`]'s order, each index with whether what is there is drawn right to left.
fn order(classes: &[Class], rtl: bool) -> Vec<(usize, bool)> {
    use Class::{Left, Number, Right, Separator};
    // Pieces, as ranges of `classes`: a number's digits with what holds them together, or
    // one character.
    let mut pieces = Vec::new();
    let mut i = 0;
    while i < classes.len() {
        let mut j = i + 1;
        if classes[i] == Number {
            while j < classes.len() {
                if classes[j] == Number {
                    j += 1;
                } else if classes[j] == Separator && classes.get(j + 1) == Some(&Number) {
                    j += 2;
                } else {
                    break;
                }
            }
        }
        pieces.push((i, j));
        i = j;
    }
    // Blocks, as ranges of `pieces`, each a run of the other direction or not: a run starts
    // and ends at a piece of the other direction and stops before one of the line's own.
    let inner = |p: (usize, usize)| match classes[p.0] {
        Left | Number => rtl,
        Right => !rtl,
        _ => false,
    };
    let own = if rtl { Right } else { Left };
    let mut blocks = Vec::new();
    let mut k = 0;
    while k < pieces.len() {
        if !inner(pieces[k]) {
            blocks.push((k, k + 1, false));
            k += 1;
            continue;
        }
        let mut end = k + 1;
        for e in k + 1..pieces.len() {
            if classes[pieces[e].0] == own {
                break;
            }
            if inner(pieces[e]) {
                end = e + 1;
            }
        }
        // Numbers with no Latin letter by them, read right to left, each stand alone.
        if rtl && !pieces[k..end].iter().any(|p| classes[p.0] == Left) {
            blocks.extend((k..end).map(|p| (p, p + 1, false)));
        } else {
            blocks.push((k, end, true));
        }
        k = end;
    }
    if rtl {
        blocks.reverse();
    }
    let mut out = Vec::with_capacity(classes.len());
    for (a, b, run) in blocks {
        let drawn_rtl = run != rtl;
        let mut put = |&(from, to): &(usize, usize)| out.extend((from..to).map(|i| (i, drawn_rtl)));
        match rtl {
            true => pieces[a..b].iter().for_each(&mut put),
            false => pieces[a..b].iter().rev().for_each(&mut put),
        }
    }
    out
}

/// `c` as a mirrored bracket shows it: an opening bracket as its closing one and back.
fn mirrored(c: char) -> char {
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        c => c,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Class::{Left as L, Neutral as Z, Number as N, Right as R, Separator as S};

    /// `classes` in the order `order` gives.
    fn put(classes: &[Class], order: &[usize]) -> Vec<Class> {
        order.iter().map(|&i| classes[i]).collect()
    }

    #[test]
    fn characters_are_classed() {
        for (c, want) in [
            ('ب', R),
            ('\u{064E}', R), // fatha, a mark
            ('؟', R),
            ('a', L),
            ('é', L),
            ('\u{0301}', L), // acute, a mark
            ('中', L),
            ('7', N),
            ('٣', N),
            ('۳', N),
            ('.', S),
            (',', S),
            (':', S),
            ('/', S),
            ('،', S),
            ('٫', S),
            (' ', Z),
            ('(', Z),
            ('%', Z),
            ('-', Z),
            ('+', Z),
        ] {
            assert_eq!(class(c), want, "{c:?}");
        }
    }

    #[test]
    fn words_are_classed_by_most_of_their_letters() {
        assert_eq!(word_class("كلمة"), R);
        assert_eq!(word_class("word"), L);
        assert_eq!(word_class("(كلمة)"), R);
        assert_eq!(word_class("ab"), L);
        assert_eq!(word_class("aبب"), R);
        assert_eq!(word_class("abب"), L);
        assert_eq!(word_class("aب"), L);
        assert_eq!(word_class("217"), N);
        assert_eq!(word_class("10:30"), N);
        assert_eq!(word_class("٢٠%"), N);
        assert_eq!(word_class("-"), Z);
        assert_eq!(word_class(""), Z);
        assert!(mostly_right_to_left([R, R, L, N, N, N]));
        assert!(!mostly_right_to_left([R, L, N]));
        assert!(!mostly_right_to_left([N, N]));
        assert!(!mostly_right_to_left([]));
    }

    #[test]
    fn arabic_is_turned_round_and_its_numbers_kept() {
        assert_eq!(reorder_chars("ةملك", true), "كلمة");
        assert_eq!(reorder_chars("كلمة", true), "ةملك");
        for number in ["217", "10:30", "1,000.5", "٢١٧", "1٫5"] {
            assert_eq!(reorder_chars(number, true), number);
        }
        // Not a number's: a point after it, a comma at its start, two separators.
        assert_eq!(reorder_chars("12.", true), ".12");
        assert_eq!(reorder_chars(",5", true), "5,");
        assert_eq!(reorder_chars("1..2", true), "2..1");
        // A minus or a percent sign after Arabic isn't the number's, as UAX #9 has it.
        assert_eq!(reorder_chars("%25", true), "25%");
        assert_eq!(reorder_chars("20-10", true), "10-20");
        // A mark drawn before its letter, as HarfBuzz gives them right to left, comes after.
        assert_eq!(reorder_chars("\u{064E}\u{0628}", true), "\u{0628}\u{064E}");
        // A word of Latin letters with a mark in a line read right to left is as it is.
        assert_eq!(reorder_chars("cafe\u{0301}", true), "cafe\u{0301}");
        assert_eq!(reorder_chars("", true), "");
    }

    #[test]
    fn brackets_read_by_their_shape_are_turned_round() {
        // "(كلمة)" shows with its brackets mirrored: "(" on the left, closing it.
        assert_eq!(reorder_shapes("(ةملك)", true), "(كلمة)");
        assert_eq!(reorder_shapes("[صن]", true), "[نص]");
        // Around Latin letters they are drawn right to left too, outside the run.
        assert_eq!(reorder_shapes("(Windows)", true), "(Windows)");
        // A PDF's characters are the ones typed, whatever shape they show in.
        assert_eq!(reorder_chars(")ةملك(", true), "(كلمة)");
        // Text read left to right turns round only its Arabic, its brackets as they are.
        assert_eq!(reorder_shapes("a(b)", false), "a(b)");
        assert_eq!(reorder_shapes("a(ةملك)", false), "a(كلمة)");
    }

    #[test]
    fn a_line_read_right_to_left_keeps_its_left_to_right_runs() {
        // A line of Arabic words with a number among them: all of it the other way round.
        assert_eq!(reorder(&[R, N, R, R, R, R], true), [5, 4, 3, 2, 1, 0]);
        // Latin words and the number after them read left to right where they are.
        assert_eq!(reorder(&[R, L, L, N, R], true), [4, 1, 2, 3, 0]);
        // Numbers a word apart are each a word.
        assert_eq!(reorder_words(&[N, N], true), [1, 0]);
        assert_eq!(reorder_words(&[R, N, N, R], true), [3, 2, 1, 0]);
        assert_eq!(reorder_words(&[R, L, N, R], true), [3, 1, 2, 0]);
        // A run of Latin letters takes what is between them, not what is after them.
        assert_eq!(reorder(&[R, L, Z, L, Z, R], true), [5, 4, 1, 2, 3, 0]);
        // Numbers with no Latin letter by them each stand alone.
        assert_eq!(reorder(&[N, Z, N], true), [2, 1, 0]);
    }

    #[test]
    fn a_line_read_left_to_right_turns_its_arabic_round() {
        assert_eq!(reorder(&[L, L, R, R, L], false), [0, 1, 3, 2, 4]);
        // A number between Arabic words is inside their run, kept left to right.
        assert_eq!(reorder(&[L, R, N, R], false), [0, 3, 2, 1]);
        assert_eq!(reorder(&[L, R, N, N, R], false), [0, 4, 2, 3, 1]);
        assert_eq!(reorder(&[L, R, Z, R, Z, L], false), [0, 3, 2, 1, 4, 5]);
        // A line with no Arabic is as it is.
        for classes in [vec![L, Z, L, N, S, N], vec![N, N], vec![Z], vec![]] {
            let n = classes.len();
            assert!(reorder(&classes, false).into_iter().eq(0..n), "{classes:?}");
        }
    }

    /// Every line of up to six characters, either way: what turning one gives, turned
    /// again, is the line as it was, so text written as it shows reads back as it was.
    #[test]
    fn turning_twice_gives_the_line_back() {
        let all = [R, L, N, S, Z];
        for n in 0..=6u32 {
            for k in 0..5usize.pow(n) {
                let classes: Vec<Class> = (0..n).map(|i| all[k / 5usize.pow(i) % 5]).collect();
                for rtl in [true, false] {
                    let once = reorder(&classes, rtl);
                    let mut sorted = once.clone();
                    sorted.sort_unstable();
                    assert!(sorted.into_iter().eq(0..n as usize), "{classes:?}");
                    let shown = put(&classes, &once);
                    let back = reorder(&shown, rtl);
                    let again: Vec<usize> = back.iter().map(|&i| once[i]).collect();
                    assert!(again.into_iter().eq(0..n as usize), "{classes:?} {rtl}");
                }
            }
        }
    }
}
