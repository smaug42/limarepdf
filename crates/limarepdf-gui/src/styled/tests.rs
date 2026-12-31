use super::*;

fn bold() -> CharStyle {
    CharStyle {
        font: FontChoice {
            bold: true,
            ..Default::default()
        },
        ..Default::default()
    }
}

/// `text` in plain style, with the characters `from..to` bold.
fn with_bold(text: &str, from: usize, to: usize) -> Styled {
    let mut s = Styled::plain(text, CharStyle::default());
    for c in &mut s.styles[from..to] {
        *c = bold();
    }
    s
}

/// Each character's boldness, as `.` and `B`.
fn marks(s: &Styled) -> String {
    s.styles
        .iter()
        .map(|c| if c.font.bold { 'B' } else { '.' })
        .collect()
}

#[test]
fn typed_text_takes_the_style_before_it() {
    let mut s = with_bold("ab", 1, 2);
    // "b" typed after the "a": plain, though the text alone can't tell it from "b"
    // typed after the "b".
    assert!(s.sync("abb", Some(2)));
    assert_eq!(marks(&s), "..B");
    let mut s = with_bold("ab", 1, 2);
    s.sync("abb", Some(3));
    assert_eq!(marks(&s), ".BB");
    // At the start, the style after it.
    let mut s = with_bold("ab", 0, 1);
    s.sync("xab", Some(1));
    assert_eq!(marks(&s), "BB.");
    // Typing over a selection takes its first character's style.
    let mut s = with_bold("a bold word", 2, 6);
    s.sync("a big word", Some(5));
    assert_eq!(marks(&s), "..BBB.....");
    // Deleting keeps the others' styles.
    let mut s = with_bold("abc", 1, 2);
    s.sync("ac", Some(1));
    assert_eq!(marks(&s), "..");
    assert!(!s.sync("ac", Some(1)));
}

#[test]
fn an_emptied_line_types_in_its_first_style() {
    let mut s = with_bold("ab", 0, 1);
    s.sync("", Some(0));
    s.sync("x", Some(1));
    assert_eq!(marks(&s), "B");
}

#[test]
fn style_commands_follow_word_processors() {
    // A selection.
    let mut s = Styled::plain("one two three", CharStyle::default());
    s.bold((4, 7));
    assert_eq!(marks(&s), "....BBB......");
    // Partly bold becomes all bold; all bold becomes plain.
    s.bold((2, 6));
    assert_eq!(marks(&s), "..BBBBB......");
    s.bold((6, 2));
    assert_eq!(marks(&s), "......B......");
    // The caret inside a word: that word.
    let mut s = Styled::plain("one two three", CharStyle::default());
    s.bold((9, 9));
    assert_eq!(marks(&s), "........BBBBB");
    // Between words, or at a word's end: what is typed next, until the caret moves.
    let mut s = Styled::plain("one two", CharStyle::default());
    s.bold((3, 3));
    assert_eq!(marks(&s), ".......");
    assert!(s.shown((3, 3)).bold);
    s.sync("oneX two", Some(4));
    assert_eq!(marks(&s), "...B....");
    s.sync("oneXY two", Some(5));
    assert_eq!(marks(&s), "...BB....");
    let mut s = Styled::plain("one two", CharStyle::default());
    s.bold((7, 7));
    s.caret_at((2, 2));
    s.caret_at((7, 7));
    s.sync("one twoX", Some(8));
    assert_eq!(marks(&s), "........");
}

#[test]
fn size_and_colour_change_the_selection_and_show_blank_when_mixed() {
    let mut s = Styled::plain("one two", CharStyle::default());
    s.set_size((0, 3), 20.0);
    s.set_color((5, 5), [1.0, 0.0, 0.0]);
    let sizes: Vec<f32> = s.styles.iter().map(|c| c.size).collect();
    assert_eq!(sizes, [20.0, 20.0, 20.0, 12.0, 12.0, 12.0, 12.0]);
    assert_eq!(s.styles[4].color, [1.0, 0.0, 0.0]);
    assert_eq!(s.styles[3].color, [0.0; 3]);
    let all = s.shown((0, 7));
    assert_eq!((all.size, all.color), (None, None));
    assert_eq!(all.font, Some(FontChoice::default()));
    let some = s.shown((0, 2));
    assert_eq!((some.size, some.color), (Some(20.0), Some([0.0; 3])));
    // At the caret: the character before it.
    assert_eq!(s.shown((3, 3)).size, Some(20.0));
    assert_eq!(s.first((4, 7)).color, [1.0, 0.0, 0.0]);
}

#[test]
fn a_line_goes_to_core_in_parts_of_one_style() {
    let mut s = Styled::plain("one two three", CharStyle::default());
    s.bold((4, 7));
    let parts = s.parts();
    let texts: Vec<&str> = parts.iter().map(|p| p.text.as_str()).collect();
    assert_eq!(texts, ["one ", "two", " three"]);
    assert_eq!(parts[1].font, PartFont::Choice(bold().font));
    assert!(Styled::plain("", CharStyle::default()).parts().is_empty());
}

#[test]
fn new_text_is_written_a_line_at_a_time_spaced_by_its_sizes() {
    let mut s = Styled::plain("", CharStyle::default());
    s.sync("Big  \n\n  small\n ", None);
    // "Big" 30 points, its line break included; the rest 10.
    s.set_size((0, 6), 30.0);
    let lines = s.lines();
    let texts: Vec<Vec<&str>> = lines
        .iter()
        .map(|(_, parts, _)| parts.iter().map(|p| p.text.as_str()).collect())
        .collect();
    // Spaces ending a line go; blank lines are left out but keep their space.
    assert_eq!(texts, [vec!["Big"], vec!["  small"]]);
    let gap = page_text::line_gap(30.0, 12.0) + page_text::line_gap(12.0, 12.0);
    assert_eq!(lines[1].0, gap);
    // A line in two styles is one line in two parts.
    let mut s = Styled::plain("one two", CharStyle::default());
    s.bold((4, 7));
    let lines = s.lines();
    assert_eq!((lines.len(), lines[0].1.len()), (1, 2));
    assert!(Styled::plain(" \n ", CharStyle::default())
        .lines()
        .is_empty());
    assert_eq!(s.end_style().font, bold().font);
}

#[test]
fn undo_takes_back_typing_and_styles_in_order() {
    let mut s = Styled::plain("one two", CharStyle::default());
    let mut h = History::new(&s);
    let mut at = 0.0;
    let mut seen = |s: &Styled, h: &mut History, sel, settled| {
        at += 0.1;
        h.observe(s, Some(sel), at, settled);
    };
    // Typing at the end, a letter a frame: one step. Each command follows a frame
    // where its selection was seen, as in the editor.
    seen(&s, &mut h, (7, 7), true);
    for (i, t) in ["one twos", "one twosx"].iter().enumerate() {
        s.sync(t, Some(8 + i));
        seen(&s, &mut h, (8 + i, 8 + i), true);
    }
    // Bold on a word, then more typing: three steps in all.
    seen(&s, &mut h, (0, 3), true);
    s.bold((0, 3));
    seen(&s, &mut h, (0, 3), true);
    seen(&s, &mut h, (9, 9), true);
    s.sync("one twosxy", Some(10));
    seen(&s, &mut h, (10, 10), true);
    assert_eq!(marks(&s), "BBB.......");
    // Each step back puts back the selection it was made with.
    assert_eq!(h.undo(&mut s), Some((9, 9)));
    assert_eq!((s.text(), marks(&s).as_str()), ("one twosx", "BBB......"));
    assert_eq!(h.undo(&mut s), Some((0, 3)));
    assert_eq!(marks(&s), ".........");
    assert_eq!(h.undo(&mut s), Some((7, 7)));
    assert_eq!(s.text(), "one two");
    assert_eq!(h.undo(&mut s), None);
    // Redo goes forward again, each step with the selection it was undone with.
    assert_eq!(h.redo(&mut s), Some((0, 3)));
    assert_eq!(h.redo(&mut s), Some((9, 9)));
    assert_eq!(marks(&s), "BBB......");
    // A change after undoing drops what could be redone.
    h.undo(&mut s);
    s.set_size((0, 3), 20.0);
    seen(&s, &mut h, (0, 3), true);
    assert_eq!(h.redo(&mut s), None);
    // Typing after a pause, or elsewhere, is a step of its own.
    let mut s = Styled::plain("ab", CharStyle::default());
    let mut h = History::new(&s);
    s.sync("abc", Some(3));
    h.observe(&s, Some((3, 3)), 1.0, true);
    s.sync("abcd", Some(4));
    h.observe(&s, Some((4, 4)), 3.0, true);
    h.observe(&s, Some((0, 0)), 3.05, true);
    s.sync("xabcd", Some(1));
    h.observe(&s, Some((1, 1)), 3.1, true);
    let mut texts = Vec::new();
    while h.undo(&mut s).is_some() {
        texts.push(s.text().to_string());
    }
    assert_eq!(texts, ["abcd", "abc", "ab"]);
    // Colours picked while the picker is open are one step.
    let mut s = Styled::plain("ab", CharStyle::default());
    let mut h = History::new(&s);
    for (i, c) in [0.2, 0.4, 0.6].iter().enumerate() {
        s.set_color((0, 2), [*c, 0.0, 0.0]);
        h.observe(&s, Some((0, 2)), i as f64 * 0.1, false);
    }
    h.observe(&s, Some((0, 2)), 0.5, true);
    s.set_color((0, 2), [1.0, 0.0, 0.0]);
    h.observe(&s, Some((0, 2)), 0.6, true);
    h.undo(&mut s);
    assert_eq!(s.styles()[0].color, [0.6, 0.0, 0.0]);
    h.undo(&mut s);
    assert_eq!(s.styles()[0].color, [0.0; 3]);
}

/// A paragraph's frame's edges are undone with its typing (batch 45's 3b-2, Q2): a drag
/// is one step however long it takes, a second drag another, key moves close together
/// one, and typing between them a step of its own; Undo and Redo put the edges back.
#[test]
fn undo_takes_back_a_frames_edges_with_the_typing() {
    let mut s = Styled::plain("ab", CharStyle::default());
    let plain = ParagraphFormat::default();
    let mut h = History::with_frame(&s, (72.0, 400.0), TextAlign::Left, plain);
    // A drag over five seconds, then let go.
    for i in 0..5 {
        h.observe_edges((72.0, 390.0 - i as f32), i as f64, true);
    }
    h.observe_edges((72.0, 386.0), 5.0, false);
    // A second drag at once.
    h.observe_edges((72.0, 380.0), 5.1, true);
    h.observe_edges((72.0, 380.0), 5.2, false);
    // Typing, then three key moves.
    s.sync("abc", Some(3));
    h.observe(&s, Some((3, 3)), 6.0, true);
    for i in 0..3 {
        h.observe_edges((72.0, 379.0 - i as f32), 7.0 + 0.2 * i as f64, false);
    }
    let mut back = Vec::new();
    while h.undo(&mut s).is_some() {
        back.push((s.text().to_string(), h.edges().unwrap().1));
    }
    let want = [("abc", 380.0), ("ab", 380.0), ("ab", 386.0), ("ab", 400.0)];
    let want: Vec<(String, f32)> = want.iter().map(|(t, e)| (t.to_string(), *e)).collect();
    assert_eq!(back, want);
    h.redo(&mut s);
    assert_eq!(h.edges(), Some((72.0, 386.0)));
    // Text with no frame has no edges to put back.
    let mut t = Styled::plain("ab", CharStyle::default());
    let mut h = History::new(&t);
    t.sync("abc", Some(3));
    h.observe(&t, Some((3, 3)), 1.0, true);
    h.undo(&mut t);
    assert_eq!(h.edges(), None);
}

/// A paragraph's alignment is undone with its typing (NEW-15): each change a step of
/// its own, as Word undoes one, typing between them another; Undo and Redo put the
/// alignment back.
#[test]
fn undo_takes_back_a_paragraphs_alignment_with_the_typing() {
    let mut s = Styled::plain("ab", CharStyle::default());
    let plain = ParagraphFormat::default();
    let mut h = History::with_frame(&s, (72.0, 400.0), TextAlign::Left, plain);
    h.observe_align(TextAlign::Centre);
    h.observe_align(TextAlign::Centre);
    s.sync("abc", Some(3));
    h.observe(&s, Some((3, 3)), 1.0, true);
    h.observe_align(TextAlign::Justified);
    let mut back = Vec::new();
    while h.undo(&mut s).is_some() {
        back.push((s.text().to_string(), h.align().unwrap()));
    }
    let want = [
        ("abc", TextAlign::Centre),
        ("ab", TextAlign::Centre),
        ("ab", TextAlign::Left),
    ];
    let want: Vec<(String, TextAlign)> = want.iter().map(|(t, a)| (t.to_string(), *a)).collect();
    assert_eq!(back, want);
    h.redo(&mut s);
    assert_eq!(h.align(), Some(TextAlign::Centre));
    assert_eq!(h.edges(), Some((72.0, 400.0)));
}

/// A paragraph's indents and spacing are undone with its typing (#241): each change a
/// step of its own, as Word undoes Increase indent, a drag of a ruler's marker one step
/// however many frames it takes, a second drag another; Undo and Redo put them back.
#[test]
fn undo_takes_back_a_paragraphs_indents_and_spacing_with_the_typing() {
    let mut s = Styled::plain("ab", CharStyle::default());
    let plain = ParagraphFormat::default();
    let mut h = History::with_frame(&s, (72.0, 400.0), TextAlign::Left, plain);
    let left = |left: f32| ParagraphFormat { left, ..plain };
    let indented = left(72.0);
    let first = |first: f32| ParagraphFormat { first, ..indented };
    h.observe_format(left(36.0), false);
    h.observe_format(left(36.0), false);
    h.observe_format(left(72.0), false);
    s.sync("abc", Some(3));
    h.observe(&s, Some((3, 3)), 1.0, true);
    // A drag of the first-line marker, then let go, then another.
    for at in [3.0, 6.0, 9.0] {
        h.observe_format(first(at), true);
    }
    h.observe_format(first(9.0), false);
    h.observe_format(first(12.0), true);
    let mut back = Vec::new();
    while h.undo(&mut s).is_some() {
        let f = h.format().unwrap();
        back.push((s.text().to_string(), f.left, f.first));
    }
    let want = [
        ("abc", 72.0, 9.0),
        ("abc", 72.0, 0.0),
        ("ab", 72.0, 0.0),
        ("ab", 36.0, 0.0),
        ("ab", 0.0, 0.0),
    ];
    let want: Vec<(String, f32, f32)> = (want.iter())
        .map(|(t, l, f)| (t.to_string(), *l, *f))
        .collect();
    assert_eq!(back, want);
    h.redo(&mut s);
    assert_eq!(h.format(), Some(left(36.0)));
    assert_eq!(h.align(), Some(TextAlign::Left));
}

#[test]
fn a_read_line_keeps_its_parts_fonts_until_changed() {
    let span = |chars, font: &str, size| TextSpan {
        chars,
        font_name: font.into(),
        font_size: size,
        fill: None,
        font_reusable: true,
        rise: 0.0,
    };
    let o = PageObject {
        id: 0,
        kind: limarepdf_core::ObjectKind::Text,
        bbox: [0.0; 4],
        frame: [0.0; 4],
        turn: 0.0,
        uncropped: None,
        text: Some("Big bold end".into()),
        font_name: Some("Helvetica".into()),
        font_size: Some(12.0),
        fill: None,
        stroke: None,
        line_width: None,
        has_fill: true,
        has_stroke: false,
        inline: false,
        see_through: false,
        font_reusable: true,
        hidden: false,
        uncertain: Vec::new(),
        baseline: None,
        dir: None,
        stops: Vec::new(),
        upright: true,
        quarter_turns: Some(0),
        vertical: false,
        spans: vec![
            span((0, 4), "Helvetica", 12.0),
            span((4, 8), "ABCDEF+Helvetica-Bold", 12.0),
            span((8, 12), "Helvetica", 12.0),
        ],
        decorations: Vec::new(),
        decorates: None,
    };
    let mut s = Styled::of(&o, FontChoice::from_name);
    let fonts: Vec<PartFont> = s.parts().iter().map(|p| p.font).collect();
    assert_eq!(
        fonts,
        [PartFont::Span(0), PartFont::Span(1), PartFont::Span(2)]
    );
    assert!(s.same_as(&Styled::of(&o, FontChoice::from_name)));
    // Typed text goes into its part.
    s.sync("Big bolder end", Some(10));
    assert_eq!(s.parts()[1].text, "bolder");
    // Bold off and on again: the part's own font once more.
    s.bold((4, 10));
    assert!(matches!(s.parts()[0].font, PartFont::Span(0)));
    assert_eq!(s.parts()[0].text, "Big ");
    assert!(matches!(s.parts()[1].font, PartFont::Choice(_)));
    s.bold((4, 10));
    assert_eq!(s.parts()[1].font, PartFont::Span(1));
    assert!(!s.same_as(&Styled::of(&o, FontChoice::from_name)));
    assert!(s.shown((0, 14)).font.is_none());
    // Two subsets of one font are one font to the inspector.
    let mut o2 = o.clone();
    o2.spans[1].font_name = "ABCDEF+Helvetica".into();
    o2.spans[2].font_name = "GHIJKL+Helvetica".into();
    let s2 = Styled::of(&o2, FontChoice::from_name);
    assert!(s2.shown((0, 12)).font.is_some());
}

/// A line `text` as read, in one part in a subset of Helvetica, 12 points.
fn read_line(text: &str) -> Styled {
    let o = PageObject {
        id: 0,
        kind: limarepdf_core::ObjectKind::Text,
        bbox: [0.0; 4],
        frame: [0.0; 4],
        turn: 0.0,
        uncropped: None,
        text: Some(text.into()),
        font_name: Some("ABCDEF+Helvetica".into()),
        font_size: Some(12.0),
        fill: None,
        stroke: None,
        line_width: None,
        has_fill: true,
        has_stroke: false,
        inline: false,
        see_through: false,
        font_reusable: false,
        hidden: false,
        uncertain: Vec::new(),
        baseline: None,
        dir: None,
        stops: Vec::new(),
        upright: true,
        quarter_turns: Some(0),
        vertical: false,
        spans: vec![TextSpan {
            chars: (0, text.chars().count()),
            font_name: "ABCDEF+Helvetica".into(),
            font_size: 12.0,
            fill: None,
            font_reusable: false,
            rise: 0.0,
        }],
        decorations: Vec::new(),
        decorates: None,
    };
    Styled::of(&o, FontChoice::from_name)
}

/// Each part's text and where it says it was in the line as read.
fn from(s: &Styled) -> Vec<(String, Option<usize>)> {
    s.parts().into_iter().map(|p| (p.text, p.from)).collect()
}

/// Words still as they were read say where they were, so their own shows can be kept:
/// a restyled word too, while it keeps its font. A word typed into, or typed onto,
/// doesn't, and is written again whole.
#[test]
fn untouched_words_say_where_they_were_read() {
    let at = |v: &[(&str, Option<usize>)]| -> Vec<(String, Option<usize>)> {
        v.iter().map(|(t, f)| (t.to_string(), *f)).collect()
    };
    let mut s = read_line("one two three");
    s.set_size((4, 7), 30.0);
    assert_eq!(
        from(&s),
        at(&[("one ", Some(0)), ("two", Some(4)), (" three", Some(7))])
    );
    let mut s = read_line("one two three");
    s.sync("one twXo three", Some(7));
    let typed_into = at(&[("one ", Some(0)), ("twXo", None), (" three", Some(7))]);
    assert_eq!(from(&s), typed_into);
    let mut s = read_line("one two three");
    s.sync("oneer two three", Some(5));
    assert_eq!(from(&s), at(&[("oneer", None), (" two three", Some(3))]));
    // In another font, a word is written anew whatever it was.
    let mut s = read_line("one two three");
    s.bold((4, 7));
    assert_eq!(from(&s)[1], ("two".to_string(), None));
    // New text was never read.
    assert_eq!(from(&with_bold("new", 0, 1))[0].1, None);
}

/// Each character's underline (or with `kind` its strike-through), as `U` and `.`.
fn decos(s: &Styled, kind: DecoKind) -> String {
    s.styles
        .iter()
        .map(|c| if c.deco(kind).on() { 'U' } else { '.' })
        .collect()
}

/// Underline and Strikethrough follow Word's rule, as Bold does (NEW-07, batch 46's 4b):
/// what is selected, else the word at the caret, else what is typed next; partly on
/// becomes all on, all on becomes off; each a style of its own. Core draws them at the
/// font's place, each line of new text its own.
#[test]
fn underline_and_strikethrough_follow_word_processors() {
    let (u, x) = (DecoKind::Underline, DecoKind::Strike);
    let mut s = Styled::plain("one two three", CharStyle::default());
    s.switch_deco((4, 7), u);
    assert_eq!(decos(&s, u), "....UUU......");
    s.switch_deco((2, 6), u);
    assert_eq!(decos(&s, u), "..UUUUU......");
    s.switch_deco((6, 2), u);
    assert_eq!(decos(&s, u), "......U......");
    assert!(s.restyled());
    // The caret inside a word: that word. Between words: what is typed next.
    let mut s = Styled::plain("one two", CharStyle::default());
    s.switch_deco((5, 5), u);
    assert_eq!(decos(&s, u), "....UUU");
    s.switch_deco((3, 3), x);
    assert!(s.shown((3, 3)).strike && !s.shown((3, 3)).underline);
    s.sync("oneX two", Some(4));
    assert_eq!(decos(&s, x), "...U....");
    // Typed inside an underline, underlined; Bold leaves it as it is.
    s.sync("oneX twoo", Some(9));
    s.bold((0, 9));
    assert_eq!(decos(&s, u), ".....UUUU");
    assert!(s.shown((5, 9)).underline && !s.shown((0, 9)).underline);
    let want = [
        Decorated {
            kind: u,
            chars: (5, 9),
            look: None,
        },
        Decorated {
            kind: x,
            chars: (3, 4),
            look: None,
        },
    ];
    assert_eq!(s.decorations(), want);
    // New text: each line its own, over its own characters.
    let mut s = Styled::plain("", CharStyle::default());
    s.sync("Signed\nand sealed", None);
    s.switch_deco((11, 17), u);
    let lines = s.lines();
    assert!(lines[0].2.is_empty());
    let over = lines[1].2.iter().map(|d| d.chars).collect::<Vec<_>>();
    assert_eq!(over, [(4, 10)]);
}

/// "one two three" written in Helvetica 12 in `colour`, "two" underlined at its font's
/// place, as read back: a line with an underline as read.
fn underlined_line(colour: [f32; 3]) -> PageObject {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 612.0, 792.0).unwrap();
    let part = TextPart {
        text: "one two three".into(),
        font: PartFont::Choice(FontChoice::default()),
        size: 12.0,
        color: colour,
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let d = Decorated {
        kind: DecoKind::Underline,
        chars: (4, 7),
        look: None,
    };
    pdf.add_text_decorated(0, (72.0, 100.0), &[part], &[d])
        .unwrap();
    let objs = pdf.page_objects(0).unwrap();
    objs.into_iter().find(|o| o.text.is_some()).unwrap()
}

/// An underline read on the page shows as Underline on, and goes to core in its own look
/// over its characters, so that core leaves it as drawn; one added beside it in its
/// colour carries on in its look, one line; one in another colour is at its font's place.
#[test]
fn a_read_underline_is_kept_in_its_look_and_carried_on_beside_it() {
    let u = DecoKind::Underline;
    let o = underlined_line([0.0; 3]);
    assert_eq!(o.decorations.len(), 1, "{:?}", o.decorations);
    let look = o.decorations[0].look.clone();
    let s = Styled::of(&o, FontChoice::from_name);
    assert!(s.shown((4, 7)).underline && !s.shown((0, 7)).underline);
    assert!(s.same_as(&Styled::of(&o, FontChoice::from_name)));
    let read = |chars| Decorated {
        kind: u,
        chars,
        look: Some(look.clone()),
    };
    assert_eq!(s.decorations(), [read((4, 7))]);
    let drawn = DrawnDeco::Look(look.bands().to_vec(), [0.0; 3]);
    assert_eq!(s.drawn_decos()[5][0], Some(drawn));
    // "two three" underlined: one line in the read look.
    let mut t = s.clone();
    t.switch_deco((4, 13), u);
    assert_eq!(t.decorations(), [read((4, 13))]);
    assert!(!t.same_as(&s));
    // Taken off, by Word's rule, as all of it was on.
    t.switch_deco((4, 13), u);
    assert!(t.decorations().is_empty());
    // "three" red: added at its font's place, the black space with the read one.
    let mut r = s.clone();
    r.set_color((8, 13), [1.0, 0.0, 0.0]);
    r.switch_deco((4, 13), u);
    let fonts = Decorated {
        kind: u,
        chars: (8, 13),
        look: None,
    };
    assert_eq!(r.decorations(), [read((4, 8)), fonts]);
}

/// Words selected across lines take Underline by Word's rule as one selection, as Bold.
#[test]
fn words_across_lines_are_underlined_as_one_selection() {
    let read = Styled::of(&underlined_line([0.0; 3]), FontChoice::from_name);
    let mut across = Across {
        lines: vec![
            (read, vec![(4, 13)]),
            (Styled::plain("cc dd", CharStyle::default()), vec![(0, 2)]),
        ],
    };
    assert!(!across.shown().underline);
    across.switch_deco(DecoKind::Underline);
    assert!(across.shown().underline, "partly on becomes all on");
    assert_eq!(decos(&across.lines[1].0, DecoKind::Underline), "UU...");
    across.switch_deco(DecoKind::Underline);
    assert!(across.lines.iter().all(|(t, _)| t.decorations().is_empty()));
    assert!(!across.shown().strike);
}

/// Words selected across lines take Bold by Word's rule as one selection, and show
/// blank where the lines mix a value.
#[test]
fn words_across_lines_are_one_selection() {
    let mut across = Across {
        lines: vec![
            (with_bold("aa bb", 3, 5), vec![(3, 5)]),
            (with_bold("cc", 0, 0), vec![(0, 2)]),
        ],
    };
    // Whether every selected character is bold, or none is.
    let all = |a: &Across, bold: bool| {
        let line = |(t, r): &(Styled, Vec<(usize, usize)>)| {
            let selected = &t.styles()[r[0].0..r[0].1];
            selected.iter().all(|s| s.font.bold == bold)
        };
        a.lines.iter().all(line)
    };
    assert!(!across.shown().bold);
    across.bold();
    assert!(across.shown().bold, "partly bold becomes all bold");
    assert!(all(&across, true));
    across.bold();
    assert!(all(&across, false));
    // The first line's unselected "aa " is left as it was.
    assert!(!across.lines[0].0.styles()[0].font.bold);
    assert_eq!(across.shown().size, Some(12.0));
    across.lines[1].0.set_size((0, 2), 20.0);
    assert_eq!(across.shown().size, None);
    across.set_size(14.0);
    assert_eq!(across.shown().size, Some(14.0));
}
