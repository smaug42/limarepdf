use super::*;

/// A paragraph's typing box lays out core's lines ([`paragraph_galley`]): a row a line,
/// each starting at its line's place with its baseline on the line's; a soft hyphen
/// shown as a hyphen where it ends a line and taking no room inside one; a justified
/// line's spaces wider by its stretch; a paragraph break and a line break each ending
/// their row; the galley's text the text as typed, which the caret goes by.
#[test]
fn a_paragraphs_box_lays_out_cores_lines_where_they_are_written() {
    let ctx = egui::Context::default();
    (ctx.run_ui(Default::default(), |_| {}).textures_delta).clear();
    let text = "One two\u{AD}thr\u{AD}ee four five\u{2029}Six\nseven";
    let chars: Vec<char> = text.chars().collect();
    let at_char = |s: &str| {
        let b = text.find(s).unwrap();
        text[..b].chars().count()
    };
    let ends = ["thr", "Six", "seven"].map(at_char);
    let ends = [ends[0], ends[1], ends[2], chars.len()];
    let mut lines = Vec::new();
    let mut from = 0;
    for (i, &to) in ends.iter().enumerate() {
        lines.push(SetLine {
            chars: (from, to),
            kept: None,
            x: if i == 1 { 80.0 } else { 72.0 },
            baseline: 100.0 + 14.0 * i as f32,
            width: 0.0,
            stretch: if i == 0 { 2.0 } else { 0.0 },
            hyphen: i == 0,
        });
        from = to;
    }
    let k = 2.0;
    let run = Run {
        chars: chars.len(),
        font: egui::FontId::proportional(12.0 * k),
        coords: VariationCoords::default(),
        color: Color32::BLACK,
        rise: 0.0,
        place: Place::Own(FontLines::STANDARD),
    };
    let at = |x: f32, y: f32| Pos2::new(10.0 + x * k, 20.0 + y * k);
    let after = (72.0, 100.0 + 14.0 * lines.len() as f32);
    let (g, origin) = paragraph_galley(&ctx, text, &[run], (&lines, after), k, &at);
    assert_eq!(g.rows.len(), lines.len());
    assert_eq!(g.job.text, text);
    for (row, l) in g.rows.iter().zip(&lines) {
        let start = origin + row.pos.to_vec2();
        let base = start.y + row.row.glyphs[0].pos.y;
        let want = at(l.x, l.baseline);
        assert!((start.x - want.x).abs() < 0.01, "{l:?}: at {}", start.x);
        assert!((base - want.y).abs() < 0.01, "{l:?}: baseline {base}");
        // Its characters, the break ending it among them where the text has one.
        let n = row.row.glyphs.len() + usize::from(row.ends_with_newline);
        assert_eq!(n, l.chars.1 - l.chars.0, "{l:?}");
    }
    let glyphs = |i: usize| &g.rows[i].row.glyphs;
    // The soft hyphen ending the first line shows; the one inside the second takes no
    // room.
    assert_eq!(glyphs(0).last().unwrap().chr, '-');
    let inside = glyphs(1).iter().position(|c| c.chr == SOFT_HYPHEN).unwrap();
    let (h, next) = (&glyphs(1)[inside], &glyphs(1)[inside + 1]);
    assert!((next.pos.x - h.pos.x).abs() < 0.01, "{h:?} {next:?}");
    // The first line's space, stretched 2 points (4 on the screen).
    let space = glyphs(0).iter().position(|c| c.chr == ' ').unwrap();
    let (s, after) = (&glyphs(0)[space], &glyphs(0)[space + 1]);
    let more = after.pos.x - s.pos.x - s.advance_width;
    assert!((more - 2.0 * k).abs() < 0.5, "stretched by {more}");
    // The paragraph break and the line break end their rows as breaks.
    assert!(g.rows[1].ends_with_newline && g.rows[2].ends_with_newline);
    // A break put in takes no character.
    assert!(!g.rows[0].ends_with_newline);
}

/// New text's rows are aligned among themselves as its lines are written (NEW-15's stage
/// 3, [`aligned_rows`]): centred under the widest, or ending where it ends, each as wide
/// as its letters, the space a row ends with left out; left and justified as laid out.
/// The galley's box stays as it was.
#[test]
fn new_text_s_rows_are_aligned_among_themselves() {
    let ctx = egui::Context::default();
    (ctx.run_ui(Default::default(), |_| {}).textures_delta).clear();
    let text = "The walrus and the carpenter\nwere walking \nclose";
    let run = Run {
        chars: text.chars().count(),
        font: egui::FontId::proportional(24.0),
        coords: VariationCoords::default(),
        color: Color32::BLACK,
        rise: 0.0,
        place: Place::Own(FontLines::STANDARD),
    };
    let (g, _) = galley(&ctx, text, &[run]);
    // Each row's letters, from and to, from its pen.
    let reaches = |g: &Galley| -> Vec<(f32, f32)> {
        (g.rows.iter())
            .map(|row| {
                let glyphs = &row.row.glyphs;
                let last = glyphs.iter().rposition(|c| !c.chr.is_whitespace()).unwrap();
                let w: f32 = glyphs[..=last].iter().map(|c| c.advance_width).sum();
                (row.pos.x, row.pos.x + w)
            })
            .collect()
    };
    let was = reaches(&g);
    assert_eq!(was.len(), 3);
    assert!(was.iter().all(|&(a, _)| a == 0.0), "{was:?}");
    let widest = was.iter().map(|&(_, b)| b).fold(0.0, f32::max);
    for how in [TextAlign::Left, TextAlign::Justified] {
        assert_eq!(reaches(&aligned_rows(g.clone(), how)), was, "{how:?}");
    }
    let centred = aligned_rows(g.clone(), TextAlign::Centre);
    for (a, b) in reaches(&centred) {
        assert!(((a + b) / 2.0 - widest / 2.0).abs() < 0.01, "{a} {b}");
    }
    let right = aligned_rows(g.clone(), TextAlign::Right);
    for (_, b) in reaches(&right) {
        assert!((b - widest).abs() < 0.01, "{b}");
    }
    assert_eq!((centred.rect, right.rect), (g.rect, g.rect));
}

/// ENH-22: the outline of text being typed is two lines, the accent and inside it one
/// that contrasts with it, so it shows on paper of the accent's colour too. Text that
/// runs over (as its editor's check says) has the outline in the caution colour and a
/// tag saying so.
#[test]
fn the_outline_shows_on_any_paper_and_says_when_text_runs_over() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    // Drawn at once, not faded in.
    ctx.all_styles_mut(|s| s.animation_time = 0.0);
    let accent = Color32::from_rgb(13, 148, 136);
    let caution = theme::tone(false, theme::Tone::Caution).unwrap();
    let drawn = |warn: Option<Overflow>| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            ..Default::default()
        };
        let frame = || {
            let mut out = ctx.run_ui(raw.clone(), |ui| {
                let runs = |t: &str| {
                    vec![Run {
                        chars: t.chars().count(),
                        font: egui::FontId::proportional(12.0),
                        coords: VariationCoords::default(),
                        color: Color32::BLACK,
                        rise: 0.0,
                        place: Place::Own(FontLines::STANDARD),
                    }]
                };
                let style = Style {
                    runs: &runs,
                    mode: PageColours::Normal,
                    accent,
                    warn: &|_| warn,
                    bands: &|_, _| Vec::new(),
                    align: TextAlign::Left,
                    fit: None,
                    turn: Turn::default(),
                };
                let (mut text, id) = ("Walrus".to_string(), ui.scope_id().with("typing"));
                let at = Pos2::new(100.0, 100.0);
                field(ui.ctx(), id, &mut text, at, &style, false, None, false);
            });
            out.textures_delta.clear();
            out
        };
        // An area is drawn from its second frame.
        frame();
        let out = frame();
        let strokes: Vec<(Rect, Color32)> = (out.shapes.iter())
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.stroke.width > 0.0 => Some((r.rect, r.stroke.color)),
                _ => None,
            })
            .collect();
        let tree = out.platform_output.accesskit_update.expect("the tree");
        let says = (tree.nodes.iter()).any(|(_, n)| n.value() == Some("Past the page edge"));
        (strokes, says)
    };
    let (strokes, says) = drawn(None);
    let outer = strokes.iter().find(|s| s.1 == accent).expect("the accent");
    let halo = theme::halo(accent);
    assert!([Color32::WHITE, Color32::BLACK].contains(&halo));
    let inner = strokes
        .iter()
        .find(|s| s.1 == halo)
        .expect("the inner line");
    assert!(
        outer.0.contains_rect(inner.0) && outer.0 != inner.0,
        "{strokes:?}"
    );
    assert!(!says, "a tag for text that fits");
    let past = Overflow {
        why: "Past the page edge",
        at: Pos2::new(300.0, 120.0),
        leftward: true,
    };
    let (strokes, says) = drawn(Some(past));
    assert!(strokes.iter().any(|s| s.1 == caution), "{strokes:?}");
    assert!(!strokes.iter().any(|s| s.1 == accent), "{strokes:?}");
    assert!(says, "no tag");
}

/// PB-35: one rule for text typed on the page, row by row. The first row that runs past
/// the page's edge, or across the middle of its height over something, says what and
/// where: at the leftmost thing it runs over, or the side of the page it crosses; a row
/// that only grazes something above or below it says nothing.
#[test]
fn text_runs_over_where_its_first_row_meets_something_or_the_pages_edge() {
    let page = Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(600.0, 800.0));
    let row = |x0: f32, x1: f32, y: f32| Rect::from_x_y_ranges(x0..=x1, y..=y + 14.0);
    let others = [
        (row(300.0, 340.0, 100.0), "Over a picture"),
        (row(200.0, 240.0, 100.0), "Over a shape"),
        // Only its last two points reach into the row's top.
        (row(100.0, 500.0, 88.0), "Over other text"),
    ];
    let at = |w: Option<Overflow>| w.map(|w| (w.why, w.at, w.leftward));
    assert_eq!(overflow(page, &[row(50.0, 180.0, 100.0)], &others), None);
    let (shape, past) = ("Over a shape", "Past the page edge");
    let into = overflow(page, &[row(50.0, 350.0, 100.0)], &others);
    assert_eq!(at(into), Some((shape, Pos2::new(200.0, 116.0), false)));
    // A row before it that runs over comes first; one past the right edge says so there.
    let rows = [row(50.0, 610.0, 80.0), row(50.0, 350.0, 100.0)];
    let right = overflow(page, &rows, &others);
    assert_eq!(at(right), Some((past, Pos2::new(600.0, 96.0), true)));
    let left = overflow(page, &[row(-20.0, 100.0, 300.0)], &others);
    assert_eq!(at(left), Some((past, Pos2::new(0.0, 316.0), false)));
    // Empty rows (nothing typed yet) run over nothing.
    assert_eq!(overflow(page, &[row(220.0, 220.0, 100.0)], &others), None);
}

/// A line in parts is drawn as it will be written: its parts on one baseline whatever
/// their sizes, raised ones above it, and each line's baseline [`line_gap`] below the
/// one before.
#[test]
fn parts_of_a_line_share_its_baseline() {
    let ctx = egui::Context::default();
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let run = |chars, size, rise| Run {
        chars,
        font: egui::FontId::proportional(size),
        coords: VariationCoords::default(),
        color: Color32::BLACK,
        rise,
        place: Place::Own(FontLines::STANDARD),
    };
    let runs = [
        run(2, 12.0, 0.0),
        run(2, 30.0, 0.0),
        run(3, 12.0, 6.0),
        run(2, 10.0, 0.0),
    ];
    let (galley, top) = ctx.fonts_mut(|f| {
        let (j, top) = job(f, "abcdef\ngh", &runs, LEADING);
        (f.layout_job(j), top)
    });
    let row = &galley.rows[0];
    let base: Vec<f32> = row.glyphs.iter().map(|g| row.pos.y + g.pos.y).collect();
    let near = |a: f32, b: f32| (a - b).abs() <= 1.0;
    assert!(near(base[0], top) && near(base[2], top), "{base:?} {top}");
    assert!(near(base[4], top - 6.0), "{base:?} {top}");
    // The second line's baseline is below the first by a quarter of the 30-pixel
    // line's height and three quarters of its own 10-pixel line's.
    let second = &galley.rows[1];
    let below = second.pos.y + second.glyphs[0].pos.y - top;
    assert!(near(below, line_gap(30.0, 10.0)), "{below}");
    assert!(near(line_gap(30.0, 10.0), 18.0) && near(line_gap(10.0, 10.0), 12.0));
    // It is 1.2 times its own size high.
    assert!(
        near(galley.size().y - second.pos.y, 12.0),
        "{:?}",
        galley.size()
    );
    // Three lines of one size: 1.2 times the size apart.
    let one = [run(8, 20.0, 0.0)];
    let (galley, _) = super::galley(&ctx, "a\nb\nc", &one);
    let bases: Vec<f32> = galley
        .rows
        .iter()
        .map(|r| r.pos.y + r.glyphs[0].pos.y)
        .collect();
    assert!(near(bases[1] - bases[0], 24.0) && near(bases[2] - bases[1], 24.0));
    // Small above big above middling: each baseline its gap below the one before, and
    // the big line's small part on its baseline.
    let mixed = [
        run(2, 10.0, 0.0),
        run(2, 30.0, 0.0),
        run(2, 8.0, 0.0),
        run(2, 14.0, 0.0),
    ];
    let (galley, top) = super::galley(&ctx, "a\nbcd\nef", &mixed);
    let base = |r: usize, g: usize| galley.rows[r].pos.y + galley.rows[r].glyphs[g].pos.y;
    assert!(near(base(0, 0), top), "{} {top}", base(0, 0));
    assert!(near(base(1, 0) - base(0, 0), line_gap(10.0, 30.0)));
    assert!(
        near(base(1, 2), base(1, 0)),
        "{} {}",
        base(1, 2),
        base(1, 0)
    );
    assert!(near(base(2, 0) - base(1, 0), line_gap(30.0, 14.0)));
}

/// The text in a typing box, and what is selected there (from the anchor to the caret),
/// after `key` with `modifiers` is pressed with the caret at `caret` in `text`.
fn after_key(
    text: &str,
    caret: usize,
    key: egui::Key,
    modifiers: egui::Modifiers,
) -> (String, (usize, usize)) {
    let ctx = egui::Context::default();
    let id = egui::Id::unique("typing");
    let mut text = text.to_string();
    let frame = |events: Vec<egui::Event>, text: &mut String| {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(600.0, 400.0))),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let runs = |t: &str| {
                vec![Run {
                    chars: t.chars().count(),
                    font: egui::FontId::proportional(20.0),
                    coords: VariationCoords::default(),
                    color: Color32::BLACK,
                    rise: 0.0,
                    place: Place::Own(FontLines::STANDARD),
                }]
            };
            let style = Style {
                runs: &runs,
                mode: PageColours::Normal,
                accent: Color32::BLUE,
                warn: &|_| None,
                bands: &|_, _| Vec::new(),
                align: TextAlign::Left,
                fit: None,
                turn: Turn::default(),
            };
            let at = Pos2::new(100.0, 100.0);
            field(ui.ctx(), id, text, at, &style, true, None, false);
        });
        out.textures_delta.clear();
    };
    frame(vec![], &mut text);
    ctx.memory_mut(|m| m.request_focus(id));
    frame(vec![], &mut text);
    select(&ctx, id, (caret, caret));
    let pressed = egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    frame(vec![pressed], &mut text);
    frame(vec![], &mut text);
    let sel = selection(&ctx, id).expect("a caret");
    (text, sel)
}

/// The text design's 5.2: the arrows, Delete and Backspace go by what readers see as one
/// character (a grapheme cluster), not by `char` as egui does: a letter typed with
/// separate accents, a flag, a Hangul syllable typed in its parts. Backspace after a
/// letter with separate accents takes off its last accent, as browsers' text boxes do,
/// so a wrong accent can be typed again.
#[test]
fn the_caret_and_deleting_go_by_what_readers_see_as_one_character() {
    use egui::{Key, Modifiers as M};
    let cafe = "Cafe\u{301}";
    let gak = "\u{1100}\u{1161}\u{11A8}";
    let cases = [
        (cafe, 5, Key::ArrowLeft, M::NONE, cafe, (3, 3)),
        (cafe, 3, Key::ArrowRight, M::NONE, cafe, (5, 5)),
        (cafe, 5, Key::ArrowLeft, M::SHIFT, cafe, (5, 3)),
        ("Cafe\u{301}!", 3, Key::Delete, M::NONE, "Caf!", (3, 3)),
        (cafe, 5, Key::Backspace, M::NONE, "Cafe", (4, 4)),
        (
            "e\u{301}\u{308}",
            3,
            Key::Backspace,
            M::NONE,
            "e\u{301}",
            (2, 2),
        ),
        ("🇬🇧!", 2, Key::ArrowLeft, M::NONE, "🇬🇧!", (0, 0)),
        ("🇬🇧!", 0, Key::ArrowRight, M::NONE, "🇬🇧!", (2, 2)),
        ("🇬🇧", 2, Key::Backspace, M::NONE, "", (0, 0)),
        (gak, 3, Key::ArrowLeft, M::NONE, gak, (0, 0)),
        (gak, 3, Key::Backspace, M::NONE, "", (0, 0)),
        (gak, 0, Key::Delete, M::NONE, "", (0, 0)),
        // An emoji with its presentation selector goes whole: the selector isn't an
        // accent.
        ("❤\u{FE0F}", 2, Key::Backspace, M::NONE, "", (0, 0)),
    ];
    for (text, caret, key, m, want, sel) in cases {
        let got = after_key(text, caret, key, m);
        assert_eq!(got, (want.to_string(), sel), "{text:?} {key:?} {m:?}");
    }
}

#[test]
fn only_what_can_be_written_is_typed() {
    let sans = FontChoice::default();
    assert_eq!(
        keep_typable("Walrus Š œ €", false, sans),
        ("Walrus Š œ €".into(), None)
    );
    // Latin, Greek and Cyrillic beyond WinAnsi, in the embedded face.
    assert_eq!(
        keep_typable("Łódź Ωmega Жук", false, sans),
        ("Łódź Ωmega Жук".into(), None)
    );
    // What no installed font has (a noncharacter here) is left out.
    assert_eq!(
        keep_typable("Seal\r\n\u{2FFFE}\tfish", false, sans),
        ("Seal\n fish".into(), Some("\u{2FFFE}".into()))
    );
    // Right-to-left scripts aren't written yet, though the face has Hebrew.
    assert_eq!(
        keep_typable("שלום", false, sans),
        (String::new(), Some("ש".into()))
    );
    // In a single line, line breaks become spaces.
    assert_eq!(
        keep_typable("Seal\r\nfish", true, sans),
        ("Seal fish".into(), None)
    );
    // Every installed font was tried, so the note points to none: what no font has,
    // right-to-left and shaped scripts and emoji sequences each have a note of their own.
    assert_eq!(note("\u{2FFFE}"), REFUSED);
    assert_eq!(note("\u{7}"), REFUSED);
    for c in ["ש", "مرحبا", "क", "ไทย"] {
        assert_eq!(note(c), SCRIPT, "{c:?}");
    }
    for s in ["👍🏽", "🇬🇧", "👨\u{200D}👩"] {
        assert_eq!(note(s), SEQUENCE, "{s:?}");
    }
}

fn installed(name: &str) -> FontChoice {
    FontChoice {
        family: crate::font_list::test_family(name),
        ..Default::default()
    }
}

/// The text design's acceptance (10): a Latin word with a letter the chosen font lacks
/// goes whole to another font, an ideograph alone, and the inspector's note names both,
/// with the fonts core writes them in, in batch 31's words.
#[test]
fn the_note_names_the_words_that_go_to_another_font() {
    crate::font_list::test_family("Limare Han Test");
    let caveat = installed("Caveat");
    assert_eq!(fallback_note(&[(caveat, "Walrus ate fish")]), None);
    // Caveat has no Greek and no Chinese.
    let text = "say Ωmega or 漢字 now";
    let gone = limarepdf_core::fallbacks(caveat, text);
    let [(omega, f), (han, g)] = &gone[..] else {
        panic!("{gone:?}");
    };
    assert_eq!((omega.trim(), han.trim()), ("Ωmega", "漢字"));
    let (f, g) = (f.family_name(), g.family_name());
    let used = match f == g {
        true => f.clone(),
        false => format!("{f} and {g}"),
    };
    let (said, why) = fallback_note(&[(caveat, text)]).expect("a note");
    let want = format!("Not in Caveat: Ωmega 漢字. Those characters use {used}.");
    assert_eq!(said, want);
    assert_eq!(why, format!("Ωmega: {f}\n漢字: {g}"));
}

/// The typing box draws each word in the font core writes it in (the text design, 5.1):
/// a word the chosen font lacks in the font it falls back to, the rest in the font
/// chosen, so the caret goes where the text will be written.
#[test]
fn a_word_the_font_lacks_is_drawn_in_the_font_it_is_written_in() {
    crate::font_list::test_family("Limare Han Test");
    let serif = installed("Source Serif 4");
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let part = TextPart {
        text: "Kan漢ji".into(),
        font: limarepdf_core::PartFont::Choice(serif),
        size: 12.0,
        color: [0.0; 3],
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let gone = limarepdf_core::fallbacks(serif, "Kan漢ji");
    let [(han, other)] = &gone[..] else {
        panic!("{gone:?}");
    };
    assert_eq!(han, "漢");
    let parts = [(part, Wanted::Standard(serif))];
    let drawn = |ctx: &egui::Context| runs(ctx, &parts, 1.0, |_| Color32::BLACK, None);
    let fonts = [serif, *other, serif];
    let want = |ctx: &egui::Context| {
        (fonts.iter())
            .map(|&f| typing_fonts::family(ctx, Wanted::Standard(f)))
            .collect::<Vec<_>>()
    };
    // Each face loads on another thread: drawn in it once it is in.
    let done = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let got = drawn(&ctx);
        let chars: Vec<usize> = got.iter().map(|r| r.chars).collect();
        assert_eq!(chars, [3, 1, 2]);
        let families: Vec<_> = got.into_iter().map(|r| r.font.family).collect();
        // In the faces' own files, not their stand-ins.
        let file =
            |f: &egui::FontFamily| matches!(f, egui::FontFamily::Name(n) if n.starts_with("file "));
        let loaded = file(&families[0]) && file(&families[1]);
        if loaded || std::time::Instant::now() > done {
            assert!(loaded, "{families:?}");
            assert_eq!(families, want(&ctx));
            assert_ne!(families[0], families[1]);
            break;
        }
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Recognised text is drawn over its scan in the fonts its invisible layer is written in
/// (core's `Setter::invisible`): right-to-left scripts too, which text that is seen
/// isn't written in yet. Arabic shows letter by letter, left to right, as the guide
/// says, not as boxes in Helvetica's stand-in (#355).
#[test]
fn recognised_arabic_is_drawn_in_a_font_that_has_it() {
    crate::font_list::test_family("Limare Arabic Test");
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let frame = |ctx: &egui::Context| {
        (ctx.run_ui(Default::default(), |_| {}).textures_delta).clear();
    };
    frame(&ctx);
    let text = "كتب كتابا";
    let part = TextPart {
        text: text.into(),
        font: PartFont::Choice(FontChoice::default()),
        size: 12.0,
        color: [0.0; 3],
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let parts = [(part, Wanted::Standard(FontChoice::default()))];
    let chars: Vec<char> = text.chars().collect();
    // Each face loads on another thread: drawn in it once it is in.
    let done = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let got = recognised_runs(&ctx, &parts, 1.0, |_| Color32::BLACK, None);
        assert_eq!(got.iter().map(|r| r.chars).sum::<usize>(), chars.len());
        // Each stretch in a face that has its letters.
        let mut at = 0;
        let drawn = got.iter().all(|r| {
            let s: String = chars[at..at + r.chars].iter().collect();
            at += r.chars;
            ctx.fonts_mut(|f| f.has_glyphs(&r.font, &s))
        });
        if drawn || std::time::Instant::now() > done {
            let families: Vec<_> = got.iter().map(|r| &r.font.family).collect();
            assert!(drawn, "{families:?}");
            break;
        }
        frame(&ctx);
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

#[test]
fn installed_fonts_type_what_they_have() {
    // Caveat has no Greek: Greek words are typed, and written in a font that has them.
    let caveat = installed("Caveat");
    assert_eq!(
        keep_typable("Жук Ωmega", false, caveat),
        ("Жук Ωmega".into(), None)
    );
    // Single emoji in a font with their outlines; a sequence goes whole though the font
    // has every part.
    let emoji = installed("Limare Emoji Test");
    assert_eq!(
        keep_typable("Seal 😀 👍🏽 fish", false, emoji),
        ("Seal 😀  fish".into(), Some("👍🏽".into()))
    );
    assert_eq!(note("👍🏽"), SEQUENCE);
    // Ctrl+B and Ctrl+I switch only to faces the family has.
    let bold = switched(caveat, true, false);
    assert!(bold.bold && !bold.italic);
    assert_eq!(switched(caveat, false, true), caveat, "no italic");
    let serif = installed("Source Serif 4");
    assert_eq!(switched(serif, true, true), serif);
    let helvetica = FontChoice::default();
    let both = switched(helvetica, true, true);
    assert!(both.bold && both.italic);
}

#[test]
fn typed_text_shows_in_the_page_colours() {
    let red = [1.0, 0.0, 0.0];
    assert_eq!(
        shown(PageColours::Normal, red),
        Color32::from_rgb(255, 0, 0)
    );
    for mode in [
        PageColours::Dark,
        PageColours::Sepia,
        PageColours::HighContrast,
    ] {
        let [r, g, b] = mode.pixel([0, 0, 0]);
        assert_eq!(
            shown(mode, [0.0; 3]),
            Color32::from_rgb(r, g, b),
            "{mode:?}"
        );
    }
    // Black text on dark paper is light.
    assert!(shown(PageColours::Dark, [0.0; 3]).r() > 200);
}

/// Kerning pairs (AV, To, Te, WA), a ligature (fi) and an accented letter.
const SET: &str = "AVATAR To Te fine WAVE café";

/// Helvetica (drawn in its Liberation face, written kerned with its pairs) and installed
/// fonts: Source Serif 4 (CFF, with ligatures) and Caveat (TrueType, variable).
fn half_pixel_fonts() -> [FontChoice; 3] {
    [
        FontChoice::default(),
        installed("Source Serif 4"),
        installed("Caveat"),
    ]
}

/// [`SET`] written in `f` at 12 points from (20, 40) on a page of its own: the document's
/// bytes, and where each character starts along the line, in points, as LimarePDF reads it
/// back (and where the last one ends).
fn written(f: FontChoice) -> (Vec<u8>, Vec<f32>) {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 600.0, 200.0).unwrap();
    (pdf.add_text(0, (20.0, 40.0), SET, f, 12.0, [0.0; 3])).unwrap();
    let bytes = pdf.to_bytes().unwrap();
    let back = limarepdf_core::Pdf::from_bytes(&bytes, None).unwrap();
    let line = (back.page_objects(0).unwrap().into_iter())
        .find(|o| o.text.as_deref() == Some(SET))
        .expect("the line written");
    (bytes, line.stops)
}

/// Where the typing box draws each character of [`SET`] in `f` at 12 points, `k` pixels a
/// point, that starts a glyph, once its face has loaded (a minute at most): its index, and
/// how far along the line it starts, in pixels.
fn drawn(ctx: &egui::Context, f: FontChoice, k: f32) -> Vec<(usize, f32)> {
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let part = TextPart {
        text: SET.into(),
        font: limarepdf_core::PartFont::Choice(f),
        size: 12.0,
        color: [0.0; 3],
        rise: 0.0,
        from: None,
        origins: Vec::new(),
    };
    let parts = [(part, Wanted::Standard(f))];
    let done = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let runs = runs(ctx, &parts, k, |_| Color32::BLACK, None);
        // In the face's own file, or Helvetica's Liberation face, not a stand-in.
        let loaded = (runs.iter()).all(|r| match &r.font.family {
            egui::FontFamily::Name(n) if f.is_standard() => &**n == "Liberation Sans",
            egui::FontFamily::Name(n) => n.starts_with("file "),
            _ => false,
        });
        if loaded || std::time::Instant::now() > done {
            assert!(loaded, "{runs:?}");
            let (g, _) = galley(ctx, SET, &runs);
            let row = &g.rows[0];
            let (mut pen, mut out) = (0.0, Vec::new());
            for (i, g) in row.glyphs.iter().enumerate() {
                if g.advance_width > 0.0 {
                    // epaint draws a glyph at its pen position to the nearest quarter
                    // pixel (its sub-pixel bins), the whole pixel in `pos`.
                    let at = (pen * 4.0_f32).round() / 4.0;
                    assert_eq!(g.pos.x, at.floor(), "character {i}'s pen at {pen}");
                    out.push((i, row.pos.x + at));
                }
                pen += g.advance_width;
            }
            return out;
        }
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// `s` written at (20, 40) on a page, and read back: the page, and each band's box (each
/// path's), in pixels at `k` from the line's start and its baseline, left to right.
fn written_bands(s: &Styled, k: f32) -> (limarepdf_core::Pdf, Vec<[f32; 4]>) {
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 600.0, 200.0).unwrap();
    (pdf.add_text_decorated(0, (20.0, 40.0), &s.parts(), &s.decorations())).unwrap();
    let back = limarepdf_core::Pdf::from_bytes(&pdf.to_bytes().unwrap(), None).unwrap();
    let mut bands: Vec<[f32; 4]> = (back.page_objects(0).unwrap().into_iter())
        .filter(|o| o.kind == ObjectKind::Path)
        .map(|o| o.bbox)
        .map(|b| [b[0] - 20.0, b[1] - 40.0, b[2] - 20.0, b[3] - 40.0].map(|v| v * k))
        .collect();
    bands.sort_by(|a, b| a[0].total_cmp(&b[0]));
    (back, bands)
}

/// The runs the typing box draws `parts` in at `k` pixels a point, once their faces have
/// loaded (`loaded`, of each one's family's name, in order), within a minute.
fn loaded_runs(
    ctx: &egui::Context,
    parts: &[(TextPart, Wanted)],
    k: f32,
    loaded: impl Fn(&[&str]) -> bool,
) -> Vec<Run> {
    let done = std::time::Instant::now() + std::time::Duration::from_secs(60);
    loop {
        let runs = runs(ctx, parts, k, |_| Color32::BLACK, None);
        let names: Option<Vec<&str>> = (runs.iter())
            .map(|r| match &r.font.family {
                egui::FontFamily::Name(n) => Some(&**n),
                _ => None,
            })
            .collect();
        let all = names.is_some_and(|n| loaded(&n));
        if all || std::time::Instant::now() > done {
            assert!(all, "{runs:?}");
            return runs;
        }
        ctx.run_ui(Default::default(), |_| {})
            .textures_delta
            .clear();
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// The bands the typing box draws over `s` (its text `text`) in `runs`: each one's box,
/// in pixels from the line's start and the baseline of the glyph under its middle, in the
/// order drawn. (A band goes on its glyphs' baseline, and egui may lay a run in another
/// face a pixel off the line's: `parts_of_a_line_share_its_baseline`.)
fn drawn_bands(ctx: &egui::Context, s: &Styled, text: &str, runs: &[Run]) -> Vec<[f32; 4]> {
    let (g, _) = galley(ctx, text, runs);
    let bands = char_bands(runs, &s.drawn_decos(), &|_| Color32::BLACK);
    let row = &g.rows[0];
    let baseline = |x: f32| {
        let under = (row.glyphs.iter()).rfind(|gl| row.pos.x + gl.pos.x <= x);
        row.pos.y + under.unwrap_or(&row.glyphs[0]).pos.y
    };
    (band_rects(&g, Pos2::ZERO, &bands, &[]).into_iter())
        .map(|(r, _)| {
            let y = baseline(r.center().x);
            [r.min.x, r.min.y - y, r.max.x, r.max.y - y]
        })
        .collect()
}

/// Underlines and strike-throughs are drawn while typing where they are written
/// (NEW-07's acceptance, 10): at 2 pixels a point, each band's ends, top and bottom within
/// 0.13 px of the band core writes, in Helvetica (its AFM place, drawn in its Liberation
/// face) and an installed face (its own underline, its look-alike's strike-out).
#[test]
fn bands_are_drawn_where_they_are_written() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let k = 2.0;
    let text = "Signed and sealed";
    for f in [FontChoice::default(), installed("Source Serif 4")] {
        let look = CharStyle {
            font: f,
            ..CharStyle::default()
        };
        let mut s = Styled::plain(text, look);
        s.switch_deco((0, 6), DecoKind::Underline);
        s.switch_deco((11, 17), DecoKind::Strike);
        let (_, want) = written_bands(&s, k);
        // Drawn, once the face has loaded, as the typing box draws it.
        let parts: Vec<(TextPart, Wanted)> = (s.parts().into_iter())
            .map(|p| (p, Wanted::Standard(f)))
            .collect();
        let runs = loaded_runs(&ctx, &parts, k, |names| {
            (names.iter()).all(|n| match f.is_standard() {
                true => *n == "Liberation Sans",
                false => n.starts_with("file "),
            })
        });
        let got = drawn_bands(&ctx, &s, text, &runs);
        assert_eq!(got.len(), 2, "{} {got:?}", f.family_name());
        assert_eq!(want.len(), 2, "{} {want:?}", f.family_name());
        for (g, w) in got.iter().zip(&want) {
            let off = (0..4).map(|i| (g[i] - w[i]).abs()).fold(0.0, f32::max);
            let name = f.family_name();
            assert!(off <= 0.13, "{name}: drawn {g:?}, written {w:?}");
        }
    }
}

/// Bands over text a standard font is written in its embedded face are drawn while typing
/// where they are written (PB-102): "Ωmega test" in Helvetica, all of it written in
/// Helvetica's Liberation face (WinAnsi has no Ω, and a standard font is written as
/// itself only when all its text is WinAnsi), underlined and struck through. Each band
/// written, and the band of its kind drawn over its middle, are within 0.02 em top and
/// bottom.
#[test]
fn bands_over_text_written_in_a_standard_fonts_face_are_drawn_where_they_are_written() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let k = 2.0;
    let text = "Ωmega test";
    let f = FontChoice::default();
    let look = CharStyle {
        font: f,
        ..CharStyle::default()
    };
    let em = look.size * k;
    let mut s = Styled::plain(text, look);
    s.switch_deco((0, 10), DecoKind::Underline);
    s.switch_deco((0, 10), DecoKind::Strike);
    let (back, want) = written_bands(&s, k);
    // Written as it should be first: all of it in the Liberation face.
    let line = (back.page_objects(0).unwrap().into_iter())
        .find(|o| o.kind == ObjectKind::Text)
        .unwrap();
    let fonts: Vec<_> = (line.spans.iter())
        .map(|p| (p.chars, p.font_name.as_str()))
        .collect();
    let as_planned =
        fonts.len() == 1 && fonts[0].0 == (0, 10) && fonts[0].1.ends_with("+LiberationSans");
    assert!(as_planned, "{fonts:?}");
    let parts: Vec<(TextPart, Wanted)> = (s.parts().into_iter())
        .map(|p| (p, Wanted::Standard(f)))
        .collect();
    let runs = loaded_runs(&ctx, &parts, k, |n| {
        n.iter().all(|n| *n == "Liberation Sans")
    });
    let got = drawn_bands(&ctx, &s, text, &runs);
    let off = bands_off(&want, &got, em);
    let ok = off.len() == 2 && off.iter().all(|o| o.0 <= 0.02);
    assert!(ok, "off by (ems), written, drawn: {off:#?}");
}

/// Each band of `want` (written), against the band of its kind in `got` (drawn) over its
/// middle: how far apart their tops and bottoms are, at most, in ems of `em` pixels,
/// and the two.
fn bands_off(want: &[[f32; 4]], got: &[[f32; 4]], em: f32) -> Vec<(f32, [f32; 4], [f32; 4])> {
    let under = |b: &[f32; 4]| b[1] + b[3] > 0.0;
    let mut off = Vec::new();
    for w in want {
        let mid = (w[0] + w[2]) / 2.0;
        let g = (got.iter())
            .find(|g| under(g) == under(w) && g[0] <= mid && mid <= g[2])
            .unwrap_or_else(|| panic!("nothing drawn over {w:?}: {got:?}"));
        let by = (g[1] - w[1]).abs().max((g[3] - w[3]).abs()) / em;
        off.push((by, *w, *g));
    }
    off
}

/// Bands over a line kept in its own font, edited, are drawn while typing where they are
/// written (PB-102): a line in Helvetica, "Walrus ends", edited to "Walrus Ωmega 漢字
/// ends", all of it underlined and struck through. "Walrus" and "ends" keep the line's
/// Helvetica; "Ωmega 漢字" can't, and goes to Helvetica set anew: "Ωmega" in its
/// Liberation face, "漢字" in a face with Han. Each band written, and the band of its kind
/// drawn over its middle, are within 0.02 em top and bottom.
#[test]
fn bands_over_a_kept_lines_new_words_are_drawn_where_they_are_written() {
    crate::font_list::test_family("Limare Han Test");
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let k = 2.0;
    let size = 14.0;
    let mut pdf = limarepdf_core::Pdf::new();
    pdf.insert_blank(0, 600.0, 200.0).unwrap();
    let f = FontChoice::default();
    (pdf.add_text(0, (20.0, 40.0), "Walrus ends", f, size, [0.0; 3])).unwrap();
    let line = |pdf: &limarepdf_core::Pdf| {
        (pdf.page_objects(0).unwrap().into_iter())
            .find(|o| o.kind == ObjectKind::Text)
            .unwrap()
    };
    let o = line(&pdf);
    let fonts = pdf.line_fonts(0, o.id).unwrap();
    let text = "Walrus Ωmega 漢字 ends";
    let mut s = Styled::of(&o, crate::editor::font_of);
    assert!(s.sync(text, Some(15)));
    let n = text.chars().count();
    s.switch_deco((0, n), DecoKind::Underline);
    s.switch_deco((0, n), DecoKind::Strike);
    let change = crate::editor::text_change(&s, &o);
    (pdf.edit_texts_decorated(0, &[(o.id, change, s.decorations())])).unwrap();
    let back = limarepdf_core::Pdf::from_bytes(&pdf.to_bytes().unwrap(), None).unwrap();
    // Written as it should be first: "Ωmega" in the Liberation face, "漢字" in a face of
    // its own (an installed one with Han, else the test's), the rest in Helvetica.
    let edited = line(&back);
    let fonts_written: Vec<_> = (edited.spans.iter())
        .map(|p| (p.chars, p.font_name.as_str()))
        .collect();
    let font_at = |c: usize| {
        (fonts_written.iter())
            .find(|(r, _)| r.0 <= c && c < r.1)
            .map_or("", |p| p.1)
    };
    let as_planned = font_at(0) == "Helvetica"
        && font_at(8).ends_with("+LiberationSans")
        && !["", "Helvetica"].contains(&font_at(13))
        && !font_at(13).ends_with("+LiberationSans")
        && font_at(17) == "Helvetica";
    assert!(as_planned, "{fonts_written:?}");
    // Each band's box, in pixels from the line's start and its baseline.
    let mut want: Vec<[f32; 4]> = (back.page_objects(0).unwrap().into_iter())
        .filter(|o| o.kind == ObjectKind::Path)
        .map(|o| o.bbox)
        .map(|b| [b[0] - 20.0, b[1] - 40.0, b[2] - 20.0, b[3] - 40.0].map(|v| v * k))
        .collect();
    want.sort_by(|a, b| a[0].total_cmp(&b[0]));
    // Drawn as the line being edited is drawn, once the Han face has loaded.
    let parts = crate::editor::drawn_pieces(&o, &fonts, &s);
    let runs = loaded_runs(&ctx, &parts, k, |n| {
        n.iter().any(|n| n.starts_with("file "))
    });
    let got = drawn_bands(&ctx, &s, text, &runs);
    let off = bands_off(&want, &got, size * k);
    let ok = off.len() >= 4 && off.iter().all(|o| o.0 <= 0.02);
    assert!(ok, "off by (ems), written, drawn: {off:#?}");
}

/// A band read from the page is drawn in its own look and colour (as the page shows it),
/// at the run's size; one at the font's place in the run's colour.
#[test]
fn a_read_band_is_drawn_in_its_look() {
    let run = Run {
        chars: 3,
        font: egui::FontId::proportional(20.0),
        coords: VariationCoords::default(),
        color: Color32::RED,
        rise: 0.0,
        place: Place::Own(FontLines::STANDARD),
    };
    let look = DrawnDeco::Look(vec![(-0.1, 0.05), (-0.2, 0.05)], [0.0, 0.0, 1.0]);
    let decos = [
        [None, None],
        [Some(look), Some(DrawnDeco::Font)],
        [None, None],
    ];
    let shown = |c: [f32; 3]| Color32::from_rgb(0, 0, (c[2] * 255.0) as u8);
    let bands = char_bands(&[run], &decos, &shown);
    assert!(bands[0].is_empty() && bands[2].is_empty());
    let blue = Color32::from_rgb(0, 0, 255);
    let strike = FontLines::STANDARD.strike;
    let want = [
        (-2.0, 1.0, blue),
        (-4.0, 1.0, blue),
        (strike.0 * 20.0, strike.1 * 20.0, Color32::RED),
    ];
    assert_eq!(bands[1], want);
}

/// The typing box draws text where it will be written (the text design's acceptance,
/// 10): at 2 pixels a point, each character starting a glyph starts within half a pixel
/// of where LimarePDF reads it back from the line written.
#[test]
fn each_character_is_drawn_within_half_a_pixel_of_where_it_is_written() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let k = 2.0;
    for f in half_pixel_fonts() {
        let (_, stops) = written(f);
        let at: Vec<(usize, f32, f32)> = (drawn(&ctx, f, k).into_iter())
            .map(|(i, x)| (i, x, stops[i] * k))
            .collect();
        assert!(
            at.iter().all(|&(_, x, want)| (x - want).abs() <= 0.5),
            "{} {SET:?}: each character's drawn and written place, in pixels: {at:?}",
            f.family_name()
        );
    }
}

/// The typing box's word starts against Poppler's reading of the line written: each
/// word's start, as `pdftotext -bbox` gives it, within half a pixel at 2 pixels a point
/// of where the typing box draws it. Opt-in: `cargo test -p limarepdf-gui --bin limarepdf
/// -- --ignored cross_check`.
#[test]
#[ignore]
fn cross_check_word_starts_with_pdftotext() {
    let ctx = egui::Context::default();
    crate::theme::install(&ctx);
    let k = 2.0;
    let dir = std::env::temp_dir().join(format!("limarepdf-half-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // Where each word starts in `SET`, by character.
    let starts: Vec<usize> = (SET.split_word_bound_indices())
        .filter(|(_, w)| !w.trim().is_empty())
        .map(|(b, _)| SET[..b].chars().count())
        .collect();
    for f in half_pixel_fonts() {
        let (bytes, _) = written(f);
        let path = dir.join("line.pdf");
        std::fs::write(&path, bytes).unwrap();
        let out =
            limarepdf_core::child_seam::output(std::process::Command::new("pdftotext").args([
                "-bbox".as_ref(),
                path.as_os_str(),
                "-".as_ref(),
            ]))
            .expect("pdftotext (Poppler) installed");
        let html = String::from_utf8_lossy(&out.stdout);
        let mins: Vec<f32> = (html.split("<word xMin=\"").skip(1))
            .map(|w| w.split('"').next().unwrap().parse().unwrap())
            .collect();
        assert_eq!(mins.len(), starts.len(), "{}: {html}", f.family_name());
        let drawn = drawn(&ctx, f, k);
        for (&i, x_min) in starts.iter().zip(mins) {
            let (_, x) = drawn.iter().find(|d| d.0 == i).expect("its first glyph");
            let want = (x_min - 20.0) * k;
            assert!(
                (x - want).abs() <= 0.5,
                "{}: the word at {i} drawn at {x}, Poppler's at {want}",
                f.family_name()
            );
        }
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
