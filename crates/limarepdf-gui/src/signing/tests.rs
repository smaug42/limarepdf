use super::*;

fn file(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("limarepdf-sign-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir.join("signatures.txt")
}

/// Esc closes the Create window only while closing it loses nothing: the name it was
/// filled in with doesn't count, a stroke, other text or an image does.
#[test]
fn create_holds_work_once_drawn_typed_or_chosen() {
    let fresh = Create::new(SignRole::Signature, "Sam Lee");
    assert!(!fresh.staged());
    let mut c = Create::new(SignRole::Signature, "Sam Lee");
    c.strokes.push(vec![(1.0, 1.0)]);
    assert!(c.staged());
    let mut c = Create::new(SignRole::Initials, "Sam Lee");
    c.text.push('X');
    assert!(c.staged());
    let mut c = Create::new(SignRole::Signature, "");
    c.picture = Some(PathBuf::from("sig.png"));
    assert!(c.staged());
}

/// Picking another tool closes the Create window.
#[test]
fn another_tool_closes_create() {
    let mut ed = crate::editor::Editor::default();
    ed.set_tool(crate::editor::Tool::Sign);
    ed.sign.start_create(SignRole::Signature, "Sam Lee", None);
    assert!(ed.sign.create.is_some());
    ed.set_tool(crate::editor::Tool::Read);
    assert!(ed.sign.create.is_none());
}

/// Saved through the safe writer (R04): the file is replaced in one step, not written
/// into, so another name for the old file (a hard link) keeps the old contents.
#[test]
fn saved_in_one_step() {
    let f = file("one-step");
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, "ink = blue\n").unwrap();
    let other = f.with_file_name("other.txt");
    std::fs::hard_link(&f, &other).unwrap();
    assert_eq!(SignKit::from_file(Some(f.clone())).save().unwrap(), None);
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "ink = blue\n");
    assert!(std::fs::read_to_string(&f)
        .unwrap()
        .starts_with("ink = blue\ndate = "));
    std::fs::remove_dir_all(f.parent().unwrap()).unwrap();
}

#[test]
fn signatures_are_saved_and_read_back() {
    let f = file("saved");
    let mut k = SignKit::from_file(Some(f.clone()));
    assert!(k.signatures.is_empty() && k.color == InkColor::Black);
    k.color = InkColor::Blue;
    k.date = DateStyle::MonthDayYear;
    let drawn = Saved::Drawn {
        strokes: vec![vec![(1.0, 2.0), (3.5, 4.0)], vec![(9.0, 9.0)]],
        width: 2.5,
    };
    let typed = Saved::Typed {
        text: "Sam Lee".into(),
        style: SignStyle::Zeyada,
    };
    let drawn_entry = Entry {
        saved: drawn.clone(),
        keep: true,
    };
    assert_eq!(k.add(SignRole::Signature, drawn_entry), None);
    let typed_entry = Entry {
        saved: typed.clone(),
        keep: true,
    };
    assert_eq!(k.add(SignRole::Initials, typed_entry), None);
    // Not remembered: listed now, gone next time.
    let other = Saved::Typed {
        text: "Sam".into(),
        style: SignStyle::Caveat,
    };
    let other = Entry {
        saved: other,
        keep: false,
    };
    assert_eq!(k.add(SignRole::Signature, other), None);
    assert_eq!(k.signatures.len(), 2);
    assert_eq!(k.save().unwrap(), None);
    let k = SignKit::from_file(Some(f));
    assert_eq!((k.color, k.date), (InkColor::Blue, DateStyle::MonthDayYear));
    assert_eq!(
        k.signatures,
        [Entry {
            saved: drawn,
            keep: true
        }]
    );
    assert_eq!(
        k.initials,
        [Entry {
            saved: typed,
            keep: true
        }]
    );
}

#[test]
fn remembered_pictures_are_copied_and_deleted_with_their_entry() {
    let f = file("pictures");
    let dir = f.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let original = dir.join("mine.png");
    std::fs::write(&original, b"not really a png").unwrap();
    #[cfg(unix)]
    let mode = |p: &Path| {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&original, std::fs::Permissions::from_mode(0o644)).unwrap();
    }
    let mut k = SignKit::from_file(Some(f));
    let saved = Saved::Picture {
        path: original.clone(),
        clear_paper: true,
        crop: Some([0.0, 0.25, 1.0, 0.75]),
    };
    let e = Entry { saved, keep: true };
    assert_eq!(k.add(SignRole::Signature, e), None);
    let Saved::Picture {
        path: copy, crop, ..
    } = k.signatures[0].saved.clone()
    else {
        panic!("not a picture");
    };
    assert!(copy.starts_with(dir.join("signatures")) && copy.exists());
    // The whole picture is copied; the part used stays a part of it.
    assert_eq!(std::fs::read(&copy).unwrap(), b"not really a png");
    assert_eq!(crop, Some([0.0, 0.25, 1.0, 0.75]));
    // O-06: the copy and its folder are for this user only, though the original isn't.
    #[cfg(unix)]
    {
        assert_eq!(mode(&copy), 0o600);
        assert_eq!(mode(&dir.join("signatures")), 0o700);
    }
    k.remove(SignRole::Signature, 0);
    assert!(!copy.exists() && original.exists());
}

/// BUG-14: a picture whose copy can't be kept is still listed, to use until the app
/// closes, and that is said; it isn't saved for next time.
#[test]
fn a_picture_that_can_t_be_copied_is_kept_for_the_session() {
    let f = file("picture-unkept");
    let dir = f.parent().unwrap().to_path_buf();
    std::fs::create_dir_all(&dir).unwrap();
    let original = dir.join("mine.png");
    std::fs::write(&original, b"not really a png").unwrap();
    // A file where the pictures' folder would be.
    std::fs::write(dir.join("signatures"), "a file, not a folder").unwrap();
    let mut k = SignKit::from_file(Some(f.clone()));
    let saved = Saved::Picture {
        path: original.clone(),
        clear_paper: true,
        crop: None,
    };
    let said = k.add(SignRole::Signature, Entry { saved, keep: true });
    let said = said.expect("not said");
    let start = "The signature can be used until LimarePDF closes, but LimarePDF couldn't \
                     keep a copy of its picture for next time (";
    assert!(said.starts_with(start), "{said}");
    let e = &k.signatures[0];
    assert!(!e.keep);
    assert!(matches!(&e.saved, Saved::Picture { path, .. } if *path == original));
    assert_eq!(k.save().unwrap(), None);
    assert!(SignKit::from_file(Some(f)).signatures.is_empty());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn only_five_are_kept_and_the_newest_comes_first() {
    let mut k = SignKit::from_file(None);
    for i in 0..7 {
        let saved = Saved::Typed {
            text: format!("Sam {i}"),
            style: SignStyle::Cedarville,
        };
        let e = Entry { saved, keep: true };
        assert_eq!(k.add(SignRole::Signature, e), None);
    }
    assert_eq!(k.signatures.len(), SAVED);
    assert!(matches!(&k.signatures[0].saved, Saved::Typed { text, .. } if text == "Sam 6"));
}

const DRAWING: &str = "Drawing area: sign with the mouse or a pen";
const PICTURE: &str =
    "Picture: drag around the signature, or use the arrow keys, to use only that part";

/// The Create window on a screen `size` points big, at `scale` pixels per point.
struct Win {
    ctx: egui::Context,
    c: Create,
    previews: Previews,
    size: Vec2,
    scale: f32,
}

impl Win {
    fn new(c: Create, size: Vec2, scale: f32) -> Self {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::theme::install(&ctx);
        Win {
            ctx,
            c,
            previews: Previews::default(),
            size,
            scale,
        }
    }

    /// Draws the window with `events`, and returns its AccessKit tree.
    fn frame(&mut self, events: Vec<egui::Event>) -> egui::accesskit::TreeUpdate {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            events,
            ..Default::default()
        };
        raw.viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(self.scale);
        let Win {
            ctx, c, previews, ..
        } = self;
        let mut out = ctx.run_ui(raw, |_| {
            c.show(ctx, previews, &mut InkColor::Black);
        });
        out.textures_delta.clear();
        out.platform_output
            .accesskit_update
            .expect("the window's widgets")
    }

    /// Draws the window once more, and returns what it painted.
    fn shapes(&mut self) -> Vec<egui::epaint::ClippedShape> {
        let raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            ..Default::default()
        };
        let Win {
            ctx, c, previews, ..
        } = self;
        let mut out = ctx.run_ui(raw, |_| {
            c.show(ctx, previews, &mut InkColor::Black);
        });
        out.textures_delta.clear();
        out.shapes
    }

    /// Draws the window until it has settled.
    fn settled(&mut self) -> egui::accesskit::TreeUpdate {
        for _ in 0..4 {
            self.frame(vec![]);
        }
        self.frame(vec![])
    }

    /// Moves the pointer to `pos`, pressing or releasing the primary button there.
    fn pointer(&mut self, pos: Pos2, pressed: Option<bool>) {
        let mut events = vec![egui::Event::PointerMoved(pos)];
        events.extend(pressed.map(|pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Default::default(),
        }));
        self.frame(events);
    }
}

/// Where the control named `label` is, in points.
fn bounds(tree: &egui::accesskit::TreeUpdate, label: &str) -> Rect {
    let b = tree
        .nodes
        .iter()
        .find(|(_, n)| n.label() == Some(label))
        .and_then(|(_, n)| n.bounds())
        .unwrap_or_else(|| panic!("no {label}"));
    Rect::from_min_max(
        Pos2::new(b.x0 as f32, b.y0 as f32),
        Pos2::new(b.x1 as f32, b.y1 as f32),
    )
}

/// G02: drawn, typed or chosen, the Create window and its work area stay inside a narrow,
/// short or wide window at every scale, with Use signature on screen; and what it holds
/// is kept as the window is resized.
#[test]
fn create_fits_narrow_short_and_wide_windows() {
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png");
    let sizes = [
        Vec2::new(400.0, 800.0),
        Vec2::new(700.0, 300.0),
        Vec2::new(1000.0, 450.0),
    ];
    for scale in [1.0, 1.5, 2.0] {
        for way in [Way::Draw, Way::Type, Way::Picture] {
            let mut c = Create::new(SignRole::Signature, "Sam Lee");
            c.way = way;
            c.strokes = vec![vec![(30.0, 120.0), (450.0, 40.0)], vec![(240.0, 80.0)]];
            c.text = "Sam Q. Lee".into();
            c.picture = Some(picture.clone());
            let mut w = Win::new(c, sizes[0], scale);
            for size in sizes {
                w.size = size;
                let tree = w.settled();
                let screen = Rect::from_min_size(Pos2::ZERO, size).expand(0.5);
                let id = egui::Id::unique(("dialog", "Create signature"));
                let window = w.ctx.memory(|m| m.area_rect(id)).expect("the window");
                let at = format!("{way:?} at {size:?}, scale {scale}");
                assert!(screen.contains_rect(window), "{at}: window {window:?}");
                let done = bounds(&tree, "Use signature");
                assert!(screen.contains_rect(done), "{at}: Use signature {done:?}");
                if way == Way::Draw {
                    // As wide as the window allows, and no taller than the content
                    // that shows at once (dialogs::content): whole, above the
                    // buttons, at the pad's shape.
                    let pad = bounds(&tree, DRAWING);
                    let wide =
                        pad.left() >= window.left() - 0.5 && pad.right() <= window.right() + 0.5;
                    let tall = pad.top() >= window.top() && pad.bottom() <= done.top();
                    assert!(wide && tall, "{at}: pad {pad:?}");
                    let shape = pad.width() / pad.height();
                    assert!((shape - 3.0).abs() < 0.05, "{at}: pad {pad:?}");
                }
            }
            let c = &w.c;
            assert_eq!(c.strokes.len(), 2);
            assert_eq!(c.strokes[0], [(30.0, 120.0), (450.0, 40.0)]);
            assert_eq!(c.text, "Sam Q. Lee");
            assert_eq!(c.picture.as_ref(), Some(&picture));
        }
    }
}

/// G06: drawn, typed or chosen, for a signature or initials, every control in the Create
/// window says what it is, and the handwriting styles say which one is picked.
#[test]
fn create_controls_are_named() {
    use egui::accesskit::Toggled;
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png");
    for role in [SignRole::Signature, SignRole::Initials] {
        for way in [Way::Draw, Way::Type, Way::Picture] {
            let mut c = Create::new(role, "Sam Lee");
            c.way = way;
            c.picture = Some(picture.clone());
            let tree = Win::new(c, Vec2::new(1000.0, 800.0), 1.0).settled();
            let unclear = crate::dialogs::unclear_names(&tree);
            assert_eq!(unclear, [""; 0], "{role:?}, {way:?}");
        }
    }
    let mut c = Create::new(SignRole::Signature, "Sam Lee");
    c.way = Way::Type;
    c.style = SignStyle::ALL[1];
    let tree = Win::new(c, Vec2::new(1000.0, 800.0), 1.0).settled();
    let toggled = |name: &str| {
        let n = tree.nodes.iter().find(|(_, n)| n.label() == Some(name));
        n.and_then(|(_, n)| n.toggled())
    };
    for (i, style) in SignStyle::ALL.into_iter().enumerate() {
        let on = [Toggled::False, Toggled::True][usize::from(i == 1)];
        assert_eq!(toggled(style.label()), Some(on), "{style:?}");
    }
}

/// PB-09: each handwriting style is a white card, its preview's paper filling it, in both
/// themes and chosen or not, so the paper never shows as a box on a tint.
#[test]
fn handwriting_styles_are_white_cards_in_both_themes() {
    for theme in [egui::Theme::Light, egui::Theme::Dark] {
        let mut c = Create::new(SignRole::Signature, "Sam Lee");
        c.way = Way::Type;
        c.style = SignStyle::ALL[1];
        let mut w = Win::new(c, Vec2::new(1000.0, 800.0), 1.0);
        w.ctx.set_theme(theme);
        let tree = w.settled();
        let shapes = w.shapes();
        for style in SignStyle::ALL {
            let at = bounds(&tree, style.label());
            let card = shapes.iter().find_map(|s| match &s.shape {
                egui::Shape::Rect(r)
                    if (r.rect.min - at.min).length() < 1.5
                        && (r.rect.max - at.max).length() < 1.5 =>
                {
                    Some(r.fill)
                }
                _ => None,
            });
            // White, at the opacity the window fades in with.
            let white = card.is_some_and(|c| c.r() == c.a() && c.g() == c.a() && c.b() == c.a());
            assert!(white, "{theme:?}, {style:?}: {card:?}");
        }
    }
}

/// G02: strokes are kept in the full-size pad's points, so a stroke drawn wide stays as it
/// was when the window narrows, and one drawn on the narrower pad lands where it would on
/// the full-size one; the saved signature holds them unchanged.
#[test]
fn strokes_keep_their_place_as_the_pad_resizes() {
    let c = Create::new(SignRole::Signature, "Sam Lee");
    // Tall enough not to scroll: a scroll bar takes some of the pad's width.
    let mut w = Win::new(c, Vec2::new(1000.0, 600.0), 1.0);
    let pad = bounds(&w.settled(), DRAWING);
    assert_eq!(pad.size(), PAD);
    let at = |t: f32| pad.lerp_inside(Vec2::new(t, 0.5));
    w.pointer(at(0.25), Some(true));
    for t in [0.4, 0.6, 0.75] {
        w.pointer(at(t), None);
    }
    w.pointer(at(0.75), Some(false));
    let drawn = w.c.strokes.clone();
    assert_eq!(drawn.len(), 1, "{drawn:?}");
    let near = |(x, y): (f32, f32), (u, v): (f32, f32)| (x - u).hypot(y - v) < 1.0;
    assert!(near(drawn[0][0], (120.0, 80.0)), "{drawn:?}");
    assert!(near(*drawn[0].last().unwrap(), (360.0, 80.0)), "{drawn:?}");

    w.size = Vec2::new(400.0, 800.0);
    let pad = bounds(&w.settled(), DRAWING);
    assert!(pad.width() < PAD.x && pad.right() <= w.size.x, "{pad:?}");
    assert_eq!(w.c.strokes, drawn);
    let p = pad.lerp_inside(Vec2::new(0.75, 0.25));
    w.pointer(p, Some(true));
    w.pointer(p, Some(false));
    let dot = w.c.strokes.last().cloned().unwrap();
    assert_eq!(w.c.strokes.len(), 2, "{:?}", w.c.strokes);
    assert!(near(dot[0], (360.0, 40.0)), "{dot:?}");

    w.size = Vec2::new(1000.0, 600.0);
    w.settled();
    let Ok(Entry {
        saved: Saved::Drawn { strokes, width },
        ..
    }) = w.c.entry()
    else {
        panic!("not a drawn signature");
    };
    assert_eq!((strokes, width), (vec![drawn[0].clone(), dot], PEN));
}

/// BUG-21: dragging over the chosen picture, either way, chooses the part used, which the
/// signature made keeps; a slip of the mouse doesn't, and Use the whole picture goes back
/// to all of it.
#[test]
fn dragging_over_the_picture_chooses_the_part_used() {
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png");
    let mut c = Create::new(SignRole::Signature, "Sam Lee");
    c.way = Way::Picture;
    c.picture = Some(picture.clone());
    c.clear_paper = false;
    let mut w = Win::new(c, Vec2::new(1000.0, 800.0), 1.0);
    let view = bounds(&w.settled(), PICTURE);
    let at = |u: f32, v: f32| view.lerp_inside(Vec2::new(u, v));
    w.pointer(at(0.6, 0.7), Some(true));
    for t in [0.5, 0.4, 0.3] {
        w.pointer(at(t, t + 0.05), None);
    }
    w.pointer(at(0.25, 0.2), Some(false));
    let crop = w.c.crop.expect("no part chosen");
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.01);
    assert!(near(crop, [0.25, 0.2, 0.6, 0.7]), "{crop:?}");
    // A box of a pixel or two is a slip.
    let p = at(0.1, 0.1);
    w.pointer(p, Some(true));
    w.pointer(p + Vec2::splat(6.0), None);
    w.pointer(p + Vec2::new(2.0, 1.0), Some(false));
    assert_eq!(w.c.crop, Some(crop));
    w.settled();
    let Ok(Entry {
        saved: Saved::Picture { crop: kept, .. },
        ..
    }) = w.c.entry()
    else {
        panic!("not a picture");
    };
    assert_eq!(kept, Some(crop));
    let whole = bounds(&w.settled(), "Use the whole picture").center();
    w.pointer(whole, Some(true));
    w.pointer(whole, Some(false));
    assert_eq!(w.c.crop, None);
}

/// The part used is chosen from the keyboard too (PB-21): with the picture focused, the
/// arrow keys move the part (the middle half to begin with) and Shift with them sizes it,
/// always inside the picture.
#[test]
fn the_arrow_keys_choose_the_part_used() {
    use egui::Key;
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png");
    let mut c = Create::new(SignRole::Signature, "Sam Lee");
    c.way = Way::Picture;
    c.picture = Some(picture);
    c.clear_paper = false;
    let mut w = Win::new(c, Vec2::new(1000.0, 800.0), 1.0);
    let view = bounds(&w.settled(), PICTURE);
    // A click gives the picture the keyboard and chooses nothing. (egui keeps the arrows
    // for it from the frame after it took the keyboard.)
    w.pointer(view.center(), Some(true));
    w.pointer(view.center(), Some(false));
    w.settled();
    assert_eq!(w.c.crop, None);
    let key = |key, modifiers| egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    };
    let none = egui::Modifiers::NONE;
    w.frame(vec![key(Key::ArrowRight, none)]);
    let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(x, y)| (x - y).abs() < 1e-4);
    let crop = w.c.crop.expect("no part chosen");
    assert!(near(crop, [0.27, 0.25, 0.77, 0.75]), "{crop:?}");
    w.frame(vec![key(Key::ArrowDown, egui::Modifiers::SHIFT)]);
    let crop = w.c.crop.unwrap();
    assert!(near(crop, [0.27, 0.25, 0.77, 0.77]), "{crop:?}");
    // Held against the picture's edges.
    for _ in 0..30 {
        w.frame(vec![key(Key::ArrowLeft, none), key(Key::ArrowUp, none)]);
    }
    let crop = w.c.crop.unwrap();
    assert!(near(crop, [0.0, 0.0, 0.5, 0.52]), "{crop:?}");
    for _ in 0..30 {
        w.frame(vec![key(Key::ArrowLeft, egui::Modifiers::SHIFT)]);
    }
    let crop = w.c.crop.unwrap();
    assert!(near(crop, [0.0, 0.0, NUDGE, 0.52]), "{crop:?}");
}

/// A part narrower than a step, against any edge of the picture, is sized by Shift and
/// the arrows without stopping the app (A-08): it stays inside the picture and keeps
/// some width and height, and its left and top stay put.
#[test]
fn a_narrow_part_at_an_edge_is_sized_from_the_keyboard() {
    use egui::Key;
    let picture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/images/icon.png");
    let mut c = Create::new(SignRole::Signature, "Sam Lee");
    c.way = Way::Picture;
    c.picture = Some(picture);
    c.clear_paper = false;
    let mut w = Win::new(c, Vec2::new(1000.0, 800.0), 1.0);
    let view = bounds(&w.settled(), PICTURE);
    w.pointer(view.center(), Some(true));
    w.pointer(view.center(), Some(false));
    w.settled();
    // The last five pixels of a picture 480 across, at each edge.
    let (a, b) = (5.0 / 480.0, 475.0 / 480.0);
    let parts = [
        [b, 0.25, 1.0, 0.75],
        [0.0, 0.25, a, 0.75],
        [0.25, b, 0.75, 1.0],
        [0.25, 0.0, 0.75, a],
    ];
    for part in parts {
        for key in [
            Key::ArrowLeft,
            Key::ArrowRight,
            Key::ArrowUp,
            Key::ArrowDown,
        ] {
            w.c.crop = Some(part);
            w.frame(vec![egui::Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::SHIFT,
            }]);
            let [l, t, r, b] = w.c.crop.expect("no part chosen");
            let inside = 0.0 <= l && l < r && r <= 1.0 && 0.0 <= t && t < b && b <= 1.0;
            assert!(inside, "{part:?} {key:?}: {:?}", [l, t, r, b]);
            assert_eq!([l, t], [part[0], part[1]], "{part:?} {key:?}");
        }
    }
}

#[test]
fn a_part_of_a_picture_is_remembered() {
    for crop in [None, Some([0.125, 0.5, 0.75, 1.0])] {
        for clear_paper in [true, false] {
            let s = Saved::Picture {
                path: PathBuf::from("/pictures/my signature.png"),
                clear_paper,
                crop,
            };
            assert_eq!(Saved::parse(&s.line()), Some(s.clone()), "{}", s.line());
        }
    }
    // A part outside the picture, turned inside out or not of four shares isn't read.
    for bad in [
        "cropped 0.5,0,0.2,1 clear /x.png",
        "cropped 0,0,1.5,1 keep /x.png",
        "cropped 0,0,1 clear /x.png",
        "cropped a,0,1,1 clear /x.png",
    ] {
        assert_eq!(Saved::parse(bad), None, "{bad}");
    }
}

#[test]
fn initials_come_from_the_name() {
    assert_eq!(initials_of("  sam  van lee "), "SVL");
    assert_eq!(initials_of(""), "");
}
