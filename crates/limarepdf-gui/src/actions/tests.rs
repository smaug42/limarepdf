use super::*;

/// Drawn comments selected (an arrow, a rectangle, a text box, a note): the commands that
/// don't act on comments say so, not that text or something else should be selected (the
/// stage 4 audit's A2.8).
#[test]
fn commands_greyed_for_comments_say_so() {
    let open = Ctx {
        doc: true,
        tool: Some(Tool::Select),
        ..Ctx::default()
    };
    let one = Ctx {
        annot: true,
        annots: 1,
        annot_moves: true,
        ..open
    };
    let turning = Ctx {
        annot_turns: true,
        annot_steps: true,
        ..one
    };
    let several = Ctx { annots: 3, ..one };
    // A task under way changes nothing: they never act on comments.
    let held = Ctx { held: true, ..one };
    let copied = "Comments can't be cut, copied or duplicated.";
    let ordered = "Comments are always drawn above the page's own content.";
    let lined_up = "Comments can't be aligned or spaced out.";
    let flipped = "Comments can't be flipped.";
    let acts = [
        (Act::Copy, copied),
        (Act::Cut, copied),
        (Act::Duplicate, copied),
        (Act::Order(Order::Front), ordered),
        (Act::Order(Order::Backward), ordered),
        (Act::Align(Align::Left), lined_up),
        (Act::Align(Align::Middle), lined_up),
        (Act::Distribute(Axis::Across), lined_up),
        (Act::Flip(limarepdf_core::Flip::Horizontal), flipped),
    ];
    for c in [&one, &turning, &several, &held] {
        for (a, why) in acts {
            assert!(!(get(a).enabled)(c), "{a:?} can be used");
            assert_eq!(why_not(c, get(a)), why, "{a:?}, {} selected", c.annots);
        }
    }
}

/// A greyed command says why on hover: the first thing it waits for, in the order
/// people meet them, and never only that it can't be used (for the usual states: no
/// document; one open with each tool and nothing selected; words, a line or a picture
/// selected; busy; saved).
#[test]
fn greyed_commands_say_why() {
    let open = Ctx {
        doc: true,
        tool: Some(Tool::Read),
        ..Ctx::default()
    };
    let why = |a: Act, c: &Ctx| {
        assert!(!(get(a).enabled)(c), "{a:?} can be used");
        why_not(c, get(a))
    };
    assert_eq!(why(Act::Bold, &Ctx::default()), "Open a document first.");
    assert_eq!(why(Act::Bold, &open), "Select some text first.");
    assert_eq!(why(Act::Undo, &open), "Nothing to undo.");
    assert_eq!(why(Act::Redo, &open), "Nothing to redo.");
    assert_eq!(why(Act::Copy, &open), "Select some text first.");
    // In the page view Paste can be used: the system's clipboard may hold a picture
    // (NEW-09's stage 3); in Organise it waits for pages cut or copied.
    assert!((get(Act::Paste).enabled)(&open), "Paste is greyed");
    let organising = Ctx {
        organise: true,
        ..open
    };
    assert_eq!(why(Act::Paste, &organising), "Cut or copy pages first.");
    let busy = Ctx {
        words: true,
        busy: true,
        held: true,
        ..open
    };
    assert_eq!(
        why(Act::Bold, &busy),
        "Waits until the task under way finishes."
    );
    // #252: Check online waits for the signatures' check, then for the servers; a task
    // under way doesn't hold it.
    let no_signatures = "This document has no digital signatures.";
    assert_eq!(why(Act::CheckOnline, &open), no_signatures);
    for (sig_check, said) in [
        (
            SigCheck::Pending,
            "Waits until the digital signatures are checked.",
        ),
        (
            SigCheck::Failed,
            "LimarePDF can't check this document's digital signatures.",
        ),
        (SigCheck::Asking, "Waits until the servers have answered."),
    ] {
        let c = Ctx { sig_check, ..open };
        assert_eq!(why(Act::CheckOnline, &c), said);
    }
    let ready = Ctx {
        sig_check: SigCheck::Ready,
        ..busy
    };
    assert!((get(Act::CheckOnline).enabled)(&ready));
    let line = Ctx {
        object: true,
        obj_kind: Some(ObjKind::Text),
        obj_text: true,
        obj_lines: true,
        obj_only_text: true,
        ..open
    };
    assert_eq!(why(Act::ReplaceImage, &line), "Select a picture first.");
    // Replace: no match yet, or the search running again for the document as it is.
    let match_first = "Find a match to replace first.";
    assert_eq!(why(Act::ReplaceMatch, &open), match_first);
    let waits = Ctx {
        search_waits: true,
        ..open
    };
    let waiting = "Waits until the search is done.";
    assert_eq!(why(Act::ReplaceMatch, &waits), waiting);
    let found = Ctx {
        found_match: true,
        ..open
    };
    assert!((get(Act::ReplaceMatch).enabled)(&found));
    // Replace all, besides, waits for the search to have looked through every page.
    assert_eq!(why(Act::ReplaceAll, &open), match_first);
    let running = Ctx {
        search_running: true,
        ..found
    };
    assert_eq!(why(Act::ReplaceAll, &running), waiting);
    assert!((get(Act::ReplaceMatch).enabled)(&running));
    assert!((get(Act::ReplaceAll).enabled)(&found));
    // Every greyed command in those states has a reason of its own.
    let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
    let mut states: Vec<Ctx> = tools
        .iter()
        .map(|&t| Ctx {
            tool: Some(t),
            ..open
        })
        .collect();
    states.extend([Ctx::default(), busy, line]);
    states.push(Ctx {
        words: true,
        ..open
    });
    states.push(Ctx {
        obj_kind: Some(ObjKind::Image),
        obj_text: false,
        obj_lines: false,
        obj_only_text: false,
        ..line
    });
    for c in &states {
        for a in ACTIONS.iter().filter(|a| !(a.enabled)(c)) {
            let why = why_not(c, a);
            assert!(!why.is_empty() && why != NOT_NOW, "{:?}: {why:?}", a.act);
        }
    }
}

/// The commands that leave the document as it is, or change it as typing and drags on
/// the page do: usable while a task changes it (#444). Copy and the tools are among
/// them, though some are greyed then for reasons of their own.
fn leaves_it(a: Act) -> bool {
    matches!(
        a,
        Act::About
            | Act::Open
            | Act::NewBlank
            | Act::NewFromImages
            | Act::Save
            | Act::SaveAs
            | Act::ExportText
            | Act::Extract
            | Act::Split
            | Act::CloseTab
            | Act::ToggleRecovery
            | Act::Quit
            | Act::Copy
            | Act::CopyObjectText
            | Act::CopyLinkAddress
            | Act::OpenLink
            | Act::SelectAllText
            | Act::SelectAllObjects
            | Act::SelectAllPages
            | Act::Extend(_)
            | Act::Escape
            | Act::MoveText
            | Act::UseFieldLook
            | Act::CommentName
            | Act::RedactionCodes
            | Act::MarkPatternsRedact
            | Act::AddPattern
            | Act::Find
            | Act::FindNext
            | Act::FindPrevious
            | Act::Replace
            | Act::ZoomIn
            | Act::ZoomOut
            | Act::FitWidth
            | Act::Actual
            | Act::Organise
            | Act::NextPage
            | Act::PrevPage
            | Act::FirstPage
            | Act::LastPage
            | Act::GoToPage
            | Act::NextDocument
            | Act::PrevDocument
            | Act::PagesView
            | Act::SearchView
            | Act::Bookmarks
            | Act::Comments
            | Act::FormFieldsView
            | Act::Signatures
            | Act::CheckOnline
            | Act::Spelling
            | Act::SpellAsYouType
            | Act::AddDictionary
            | Act::PrevComment
            | Act::NextComment
            | Act::ToggleHidden
            | Act::ToggleFields
            | Act::NextField
            | Act::PrevField
            | Act::Tool(_)
            | Act::CreateSign(_)
            | Act::GatherFormData
            | Act::Layout(_)
            | Act::ToggleCover
            | Act::ToggleSide
            | Act::ToggleInspector
            | Act::ToggleDock
            | Act::TogglePageLabels
            | Act::TogglePlanned
            | Act::ToggleCompact
            | Act::ToggleMinimal
            | Act::ToggleSnap
            | Act::Units(_)
            | Act::ToggleRulers
            | Act::ToggleGrid
            | Act::ToggleSnapGrid
            | Act::ToggleGuides
            | Act::Theme(_)
            | Act::Accent(_)
            | Act::PageColours(_)
            | Act::TogglePicturesToo
            | Act::Palette
            | Act::NextRegion
            | Act::PrevRegion
            | Act::DigitalIds
            | Act::TrustedCertificates
            | Act::Settings
            | Act::UserGuide
            | Act::ReportProblem
            // They open the inspector's sections, greyed while the task runs.
            | Act::Crop
            | Act::Resize
            | Act::PageLabels
            | Act::HeaderFooter
            | Act::Watermark
            | Act::Props
            | Act::Security
    )
}

/// #444: while a task changes the document, every command that would change it too,
/// or start another task, is greyed, saying it waits: in states where each can be used,
/// every command is walked. Another document's commands wait only to start a task;
/// text being typed takes Cut and Paste as before.
#[test]
fn a_task_holds_its_document_and_no_other() {
    let open = Ctx {
        doc: true,
        docs: 2,
        file: true,
        can_undo: true,
        can_redo: true,
        many_pages: true,
        form: true,
        ocr_ready: true,
        tool: Some(Tool::Read),
        ..Ctx::default()
    };
    let line = Ctx {
        object: true,
        objects: 3,
        object_moves: true,
        obj_kind: Some(ObjKind::Text),
        obj_text: true,
        obj_lines: true,
        obj_only_text: true,
        tool: Some(Tool::Select),
        ..open
    };
    let fields = Ctx {
        field_sel: true,
        fields: 3,
        field_changes: true,
        field_locked: true,
        field_look: true,
        tool: Some(Tool::Select),
        ..open
    };
    let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
    let mut states: Vec<Ctx> = (tools.iter())
        .map(|&t| Ctx {
            tool: Some(t),
            ..open
        })
        .collect();
    states.extend([
        line,
        fields,
        Ctx {
            obj_kind: Some(ObjKind::Image),
            obj_text: false,
            obj_lines: false,
            obj_only_text: false,
            ..line
        },
        Ctx {
            words: true,
            uncertain_word: true,
            found_match: true,
            marked: true,
            signing: true,
            ..open
        },
        Ctx {
            pages: true,
            cut: true,
            ..open
        },
        Ctx {
            pages: true,
            cut: true,
            organise: true,
            ..open
        },
        Ctx {
            field: true,
            ..open
        },
        Ctx {
            link: true,
            link_opens: true,
            link_address: true,
            tool: Some(Tool::Link),
            ..open
        },
        Ctx {
            annot: true,
            annot_moves: true,
            annot_file: true,
            annot_opens: true,
            point_side: true,
            point_corner: true,
            tool: Some(Tool::Select),
            ..open
        },
        Ctx {
            line_edit: true,
            paragraph: true,
            para_open: true,
            hyphen: true,
            aligns: Aligns::PageText,
            ..open
        },
        Ctx {
            page_guides: true,
            any_guides: true,
            ..open
        },
        Ctx {
            sig_check: SigCheck::Ready,
            ..open
        },
    ]);
    let mut walked = std::collections::HashSet::new();
    for s in &states {
        let held = Ctx {
            busy: true,
            held: true,
            ..*s
        };
        let usable = |a: &&Action| (a.enabled)(s) && !leaves_it(a.act);
        for a in ACTIONS.iter().filter(usable) {
            assert!(!(a.enabled)(&held), "{:?} changes a held document", a.act);
            assert_eq!(why_not(&held, a), BUSY, "{:?}", a.act);
            walked.insert(format!("{:?}", a.act));
        }
    }
    // Every command was walked: each leaves the document alone or was usable in a
    // state above.
    for a in ACTIONS.iter().filter(|a| !leaves_it(a.act)) {
        let name = format!("{:?}", a.act);
        assert!(walked.contains(&name), "{name} wasn't walked");
    }
    // Another document's: a task under way elsewhere, its own free.
    let elsewhere = Ctx {
        busy: true,
        words: true,
        found_match: true,
        ..open
    };
    let mark = Act::Mark(Mark::Highlight);
    for a in [Act::Bold, Act::RotR, Act::Delete, Act::Undo, mark] {
        let free = (get(a).enabled)(&elsewhere);
        assert!(free, "{a:?} waits in another document");
    }
    for a in [Act::Ocr, Act::RemoveBlank, Act::ReplaceAll, Act::InsertPdf] {
        assert!(!(get(a).enabled)(&elsewhere), "{a:?} doesn't wait");
    }
    // Text being typed: Cut and Paste are its own.
    let typing = Ctx {
        typing: true,
        busy: true,
        held: true,
        ..open
    };
    for a in [Act::Cut, Act::Paste] {
        assert!((get(a).enabled)(&typing), "{a:?} waits in text being typed");
    }
}

/// A greyed command's reason is said as not available now, as its own sentence (a
/// font's name keeps its capitals); the reason that says so alone isn't said twice.
#[test]
fn a_greyed_reason_is_said_as_not_available_now() {
    let pages = unavailable("Select pages first.");
    assert_eq!(pages, "Not available now. Select pages first.");
    let font = unavailable("Times New Roman has no bold.");
    assert_eq!(font, "Not available now. Times New Roman has no bold.");
    assert_eq!(unavailable(NOT_NOW), "Not available just now.");
}

#[test]
fn every_act_is_listed_once() {
    for (i, a) in ACTIONS.iter().enumerate() {
        let dup = ACTIONS[i + 1..].iter().any(|b| b.act == a.act);
        assert!(!dup, "{:?} is listed twice", a.act);
    }
}

/// Each shortcut does one thing: two commands share one only when no tool has both
/// (Ctrl+A selects all text with the read tool, all objects with the arrow).
#[test]
fn shortcuts_are_unique() {
    let tools = [Tool::Read, Tool::Select, Tool::Text, Tool::Rect, Tool::Note];
    let both = |a: &Action, b: &Action| {
        tools.iter().any(|&t| {
            [false, true].into_iter().any(|organise| {
                let c = Ctx {
                    doc: true,
                    tool: Some(t),
                    organise,
                    ..Ctx::default()
                };
                (a.enabled)(&c) && (b.enabled)(&c)
            })
        })
    };
    let select_all = [
        Act::SelectAllText,
        Act::SelectAllObjects,
        Act::SelectAllPages,
    ];
    let all = shortcuts();
    for (i, (a, k)) in all.iter().enumerate() {
        for (b, j) in &all[i + 1..] {
            let apart = select_all.contains(&a.act) && select_all.contains(&b.act);
            assert!(
                k != j || apart,
                "{:?} and {:?} share a shortcut",
                a.act,
                b.act
            );
            if k == j {
                assert!(!both(a, b), "{:?} and {:?} are on together", a.act, b.act);
            }
        }
    }
}

#[test]
fn shift_shortcuts_are_tried_first() {
    let all = shortcuts();
    let save_as = all.iter().position(|(a, _)| a.act == Act::SaveAs).unwrap();
    let save = all.iter().position(|(a, _)| a.act == Act::Save).unwrap();
    assert!(save_as < save);
}

#[test]
fn context_menus_list_registered_commands() {
    let object = Selection::Objects {
        page: 0,
        held: Vec::new(),
        loose: false,
    };
    let words = Selection::word((0, 0));
    let annot = Selection::Annot {
        page: 0,
        id: (1, 0),
    };
    for sel in [Selection::None, object, words, annot] {
        for group in context_items(&sel) {
            for &a in *group {
                get(a);
            }
        }
    }
}

/// Words' right-click menu and floating bar offer Cut and Edit text (their line, with
/// them selected); a line of page text's offers both; a picture's offers Cut (#463), and
/// not Edit text; a shape's, and pictures and lines together, offer Cut and Copy, which
/// copy objects of any kind (#240; before, a shape couldn't be copied). A line being
/// edited has Cut and Copy for what is selected in it.
#[test]
fn selections_offer_cut_and_edit_text_where_they_apply() {
    let held = |kinds: &[ObjKind]| Selection::Objects {
        page: 0,
        held: (kinds.iter().enumerate())
            .map(|(id, &kind)| crate::selection::Selected {
                id,
                kind,
                bbox: [0.0; 4],
                text: None,
            })
            .collect(),
        loose: false,
    };
    let has = |sel: &Selection, c: &Ctx, act: Act| {
        let menu = context_items(sel).iter().flat_map(|g| g.iter());
        let in_menu = menu.filter(|&&a| (get(a).enabled)(c)).any(|&a| a == act);
        let bar = toolbar_items(sel, c).into_iter().flatten();
        let in_bar = bar.map(|a| a.act).any(|a| a == act);
        (in_menu, in_bar)
    };
    let base = Ctx {
        doc: true,
        tool: Some(Tool::Read),
        ..Default::default()
    };
    let words = Ctx {
        words: true,
        ..base
    };
    let sel = Selection::word((0, 0));
    assert_eq!(has(&sel, &words, Act::Cut), (true, true), "words: Cut");
    let edit = has(&sel, &words, Act::EditObjectText);
    assert_eq!(edit, (true, true), "words: Edit");
    let line = Ctx {
        object: true,
        obj_kind: Some(ObjKind::Text),
        obj_text: true,
        obj_lines: true,
        obj_only_text: true,
        ..base
    };
    let sel = held(&[ObjKind::Text]);
    assert_eq!(has(&sel, &line, Act::Cut), (true, true), "a line: Cut");
    let edit = has(&sel, &line, Act::EditObjectText);
    assert_eq!(edit, (true, true), "a line: Edit");
    let picture = Ctx {
        object: true,
        obj_kind: Some(ObjKind::Image),
        ..base
    };
    let sel = held(&[ObjKind::Image]);
    let cut = has(&sel, &picture, Act::Cut);
    assert_eq!(cut, (true, true), "a picture: Cut");
    let edit = has(&sel, &picture, Act::EditObjectText);
    assert_eq!(edit, (false, false), "a picture: Edit");
    let both = Ctx {
        object: true,
        obj_text: true,
        obj_lines: true,
        ..base
    };
    let sel = held(&[ObjKind::Text, ObjKind::Image]);
    assert_eq!(has(&sel, &both, Act::Cut), (true, true), "both: Cut");
    assert_eq!(has(&sel, &both, Act::Copy), (true, true), "both: Copy");
    let shape = Ctx {
        object: true,
        obj_kind: Some(ObjKind::Path),
        ..base
    };
    let sel = held(&[ObjKind::Path]);
    assert_eq!(has(&sel, &shape, Act::Cut), (true, true), "a shape: Cut");
    assert_eq!(has(&sel, &shape, Act::Copy), (true, true), "a shape: Copy");
    let editing = Ctx {
        typing: true,
        line_edit: true,
        ..line
    };
    let sel = held(&[ObjKind::Text]);
    let bar: Vec<Act> = (toolbar_items(&sel, &editing).into_iter().flatten())
        .map(|a| a.act)
        .collect();
    let both = bar.contains(&Act::Cut) && bar.contains(&Act::Copy);
    assert!(both, "{bar:?}");
}

/// ENH-49: shortcuts with a punctuation key are written with its sign, as menus write
/// them ("Ctrl+,", "Ctrl+="), not its name, which egui writes off a Mac ("Ctrl+Comma").
#[test]
fn punctuation_keys_are_written_as_signs() {
    let ctx = egui::Context::default();
    // On a Mac egui writes the signs (⌘) only in fonts that have them: a frame first.
    crate::theme::install(&ctx);
    ctx.run_ui(Default::default(), |_| {})
        .textures_delta
        .clear();
    let text = |act| key_text(&ctx, &get(act).keys[0]);
    ctx.set_os(egui::os::OperatingSystem::Mac);
    assert_eq!(text(Act::Settings), "⌘,");
    assert_eq!(text(Act::ZoomIn), "⌘=");
    ctx.set_os(egui::os::OperatingSystem::Nix);
    assert_eq!(text(Act::Settings), "Ctrl+,");
    assert_eq!(text(Act::ZoomIn), "Ctrl+=");
    assert_eq!(text(Act::Save), "Ctrl+S");
    assert_eq!(text(Act::NextPage), "PageDown");
    // Arrows keep their names, which every font has.
    assert_eq!(text(Act::MovePages(PageMove::Earlier)), "Alt+Shift+Left");
}

#[test]
fn palette_search_matches_every_word() {
    let print = get(Act::Print);
    assert!(matches(print, "print"));
    assert!(matches(print, "FILE pri"));
    assert!(!matches(print, "print watermark"));
}

/// BUG-34 (audit A18): a command in a submenu is found by the submenu's name too, so
/// "theme" finds the theme's commands and "dark theme" only its Dark.
#[test]
fn palette_search_matches_the_submenu() {
    let found =
        |query: &str| -> Vec<Act> { palette_matches(query).iter().map(|a| a.act).collect() };
    let themes = [
        ThemePreference::System,
        ThemePreference::Light,
        ThemePreference::Dark,
    ];
    assert_eq!(found("theme"), themes.map(Act::Theme));
    assert_eq!(found("dark theme"), [Act::Theme(ThemePreference::Dark)]);
    let dark = Act::PageColours(PageLook::Fixed(PageColours::Dark));
    assert_eq!(found("page colours dark"), [dark]);
    assert_eq!(found("page colours").len(), 6);
}

/// #392: the command search lists the command named as typed first, then those whose
/// names start with it, then those whose names hold every word, then those found by their
/// menu's name; each kind in the commands' order. Typed in any case, with nothing
/// typed, every command is listed in their order.
#[test]
fn the_command_search_lists_the_closest_names_first() {
    let found =
        |query: &str| -> Vec<Act> { palette_matches(query).iter().map(|a| a.act).collect() };
    let recognise = [Act::Ocr, Act::Tool(Tool::OcrArea), Act::ToggleHidden];
    assert_eq!(found("Recognise text"), recognise);
    assert_eq!(found("recognised TEXT"), [Act::ToggleHidden]);
    let print = found("print");
    assert_eq!(print[0], Act::Print, "{print:?}");
    let every: Vec<Act> = ACTIONS
        .iter()
        .filter(|a| a.palette)
        .map(|a| a.act)
        .collect();
    assert_eq!(found(""), every);
    // Named alike, in their order: Theme's Dark, then Page colours' Dark.
    let dark = found("dark");
    let colours = Act::PageColours(PageLook::Fixed(PageColours::Dark));
    assert_eq!(
        dark[..2],
        [Act::Theme(ThemePreference::Dark), colours],
        "{dark:?}"
    );
}

/// NEW-15's stage 3: new text and text boxes are aligned left, centred or right, but not
/// justified (new text's lines end at Enter; a PDF text box can't keep it), and a field
/// not at all, its form aligning it: each greyed alignment says so, and with nothing to
/// align, where to click.
#[test]
fn alignments_say_why_text_can_t_take_them() {
    let all = [
        TextAlign::Left,
        TextAlign::Centre,
        TextAlign::Right,
        TextAlign::Justified,
    ];
    let mut c = Ctx {
        doc: true,
        ..Default::default()
    };
    let justify = get(Act::AlignText(TextAlign::Justified));
    for (kind, why) in [
        (
            Aligns::NewText,
            "New text's lines end at Enter: there's nothing to justify.",
        ),
        (Aligns::TextBox, "A text box can't keep justified text."),
    ] {
        c.aligns = kind;
        for how in &all[..3] {
            assert!((get(Act::AlignText(*how)).enabled)(&c), "{kind:?} {how:?}");
        }
        assert!(!(justify.enabled)(&c), "{kind:?}");
        assert_eq!(why_not(&c, justify), why);
    }
    for (kind, why) in [
        (Aligns::Field, "A field's alignment is set by its form."),
        (Aligns::Nothing, "Click in a paragraph's text first."),
    ] {
        c.aligns = kind;
        for how in all {
            let a = get(Act::AlignText(how));
            assert!(!(a.enabled)(&c), "{kind:?} {how:?}");
            assert_eq!(why_not(&c, a), why, "{how:?}");
        }
    }
    c.aligns = Aligns::PageText;
    for how in all {
        assert!((get(Act::AlignText(how)).enabled)(&c), "{how:?}");
    }
}

/// NEW-15: the text's alignments take Word's keys (⌘ on a Mac, as Word for Mac), are
/// named apart from Align objects' in the menus and the command search, and Centre is on
/// the floating bar while text is edited, after the styles, as on Word's mini toolbar;
/// for words selected after the styles too, and for lines selected with the arrow after
/// their text's commands, but not in their right-click menus.
#[test]
fn text_alignments_take_words_keys_and_names_and_centre_is_on_the_bar() {
    let keys = [
        (TextAlign::Left, Key::L),
        (TextAlign::Centre, Key::E),
        (TextAlign::Right, Key::R),
        (TextAlign::Justified, Key::J),
    ];
    for (how, key) in keys {
        assert_eq!(get(Act::AlignText(how)).keys, &[k(C, key)], "{how:?}");
        let same = |s: &KeyboardShortcut| s.logical_key == key && s.modifiers == C;
        let others = (ACTIONS.iter())
            .filter(|a| a.act != Act::AlignText(how))
            .filter(|a| a.keys.iter().any(same));
        assert_eq!(others.count(), 0, "{key:?} taken twice");
    }
    let text = spoken_title(get(Act::AlignText(TextAlign::Left)));
    let objects = spoken_title(get(Act::Align(Align::Left)));
    assert_eq!(text, "Align text: Align left");
    assert_eq!(objects, "Align objects: Align left");
    let bar = |c: &Ctx| -> Vec<Act> {
        let groups = toolbar_items(&Selection::default(), c);
        groups.into_iter().flatten().map(|a| a.act).collect()
    };
    let mut c = Ctx {
        doc: true,
        line_edit: true,
        ..Default::default()
    };
    let centre = Act::AlignText(TextAlign::Centre);
    assert!(!bar(&c).contains(&centre), "nothing to align");
    c.aligns = Aligns::PageText;
    let shown = bar(&c);
    assert!(shown.contains(&centre), "{shown:?}");
    let right = Act::AlignText(TextAlign::Right);
    assert!(!shown.contains(&right), "{shown:?}");
    // Words selected, and a line selected with the arrow.
    c.line_edit = false;
    let words = Selection::Words {
        anchor: (0, 0),
        end: (0, 3),
    };
    let line = crate::selection::Selected {
        id: 0,
        kind: ObjKind::Text,
        bbox: [72.0, 90.0, 300.0, 102.0],
        text: Some("a line".into()),
    };
    let lines = Selection::Objects {
        page: 0,
        held: vec![line],
        loose: false,
    };
    (c.words, c.object, c.obj_text, c.obj_lines) = (true, true, true, true);
    for (sel, after) in [(&words, Act::Strikethrough), (&lines, Act::CopyObjectText)] {
        let groups: Vec<Vec<Act>> = (toolbar_items(sel, &c).into_iter())
            .map(|g| g.into_iter().map(|a| a.act).collect())
            .collect();
        let at = groups.iter().position(|g| g.last() == Some(&after));
        let next = at.and_then(|i| groups.get(i + 1));
        assert_eq!(next, Some(&vec![centre]), "{groups:?}");
        let menu = context_items(sel).iter().flat_map(|g| g.iter());
        assert!(!menu.copied().any(|a| a == centre), "in the menu");
    }
}

/// BUG-34: no two commands in the palette look or sound alike: each one's submenu and
/// label, shown and named for screen readers, are its own.
#[test]
fn palette_titles_are_unique() {
    let listed: Vec<_> = ACTIONS.iter().filter(|a| a.palette).collect();
    for (i, a) in listed.iter().enumerate() {
        for b in &listed[i + 1..] {
            let (x, y) = (spoken_title(a), spoken_title(b));
            assert!(x != y, "{:?} and {:?} are both {x}", a.act, b.act);
        }
    }
    assert_eq!(spoken_title(get(Act::Print)), "Print…");
    let dark = get(Act::Theme(ThemePreference::Dark));
    assert_eq!(spoken_title(dark), "Theme: Dark");
}
