use super::*;
use hayro::hayro_interpret::font::{Glyph, GlyphRun};
use hayro::hayro_interpret::{
    interpret_page, BlendMode, ClipPath, Context, Device, DrawMode, DrawProps, Image,
    ImageDrawProps, InterpreterCache, InterpreterSettings, SoftMask,
};
use hayro::hayro_syntax::Pdf as HPdf;
use hayro::kurbo::{Affine, BezPath, Rect};
use lopdf::dictionary;

const FONTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/fonts/");

/// A device that notes the glyph of each outline glyph drawn, in order.
struct Drawn(Vec<u32>);

impl<'a> Device<'a> for Drawn {
    fn draw_path(&mut self, _: &BezPath, _: DrawProps<'a>, _: &DrawMode) {}
    fn push_clip_path(&mut self, _: &ClipPath) {}
    fn push_transparency_group(
        &mut self,
        _: f32,
        _: Option<SoftMask<'a>>,
        _: BlendMode,
        _: bool,
        _: bool,
    ) {
    }
    fn draw_glyph_run(&mut self, run: &GlyphRun<'_, 'a>, _: DrawProps<'a>, _: &DrawMode) {
        for g in run.glyphs() {
            if let Glyph::Outline(o) = &**g {
                self.0.push(o.glyph_id().to_u32());
            }
        }
    }
    fn draw_image(&mut self, _: Image<'a, '_>, _: ImageDrawProps<'a>) {}
    fn pop_clip(&mut self) {}
    fn pop_transparency_group(&mut self) {}
}

/// The glyph of each of `codes` (two bytes each when `two`) in font `font` as hayro draws
/// it, on a page showing them, and as [`OwnFont`] finds it.
fn both(mut p: Pdf, font: Dictionary, codes: &[u32], two: bool) -> (Vec<u32>, Vec<u32>) {
    let font = p.doc.add_object(font);
    p.insert_blank(0, 300.0, 200.0).unwrap();
    let hex: String = (codes.iter())
        .map(|c| match two {
            true => format!("{c:04X}"),
            false => format!("{c:02X}"),
        })
        .collect();
    let content = format!("BT /F1 10 Tf 10 100 Td <{hex}> Tj ET").into_bytes();
    let s = p.doc.add_object(Stream::new(Dictionary::new(), content));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    let dict = p.doc.get_dictionary(font).unwrap();
    let own = OwnFont::read(&p.doc, dict, &FontCtx::new(&p.doc, dict))
        .ok()
        .unwrap();
    let ours = codes.iter().map(|&c| own.glyph(c).to_u32()).collect();
    let hayro = HPdf::new(p.to_bytes().unwrap()).unwrap();
    let page = hayro.pages().first().unwrap();
    let cache = InterpreterCache::new();
    let full = Rect::new(0.0, 0.0, 300.0, 200.0);
    let settings = InterpreterSettings::default();
    let mut ctx = Context::new(Affine::IDENTITY, full, &cache, page.xref(), settings);
    let mut drawn = Drawn(Vec::new());
    interpret_page(page, &mut ctx, &mut drawn);
    (drawn.0, ours)
}

/// A simple font of `subtype` with `program` under `key` (its stream's entries `extra`),
/// descriptor flags `flags` and `/Encoding` `encoding`, in `p`.
fn simple(
    p: &mut Pdf,
    subtype: &str,
    (key, extra, program): (&str, Dictionary, Vec<u8>),
    flags: i64,
    encoding: Option<Object>,
) -> Dictionary {
    let program = p.doc.add_object(Stream::new(extra, program));
    let fd = p.doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "ABCDEF+Test", "Flags" => flags,
        key => program,
    });
    let mut font = dictionary! {
        "Type" => "Font", "Subtype" => subtype, "BaseFont" => "ABCDEF+Test",
        "FontDescriptor" => fd,
    };
    if let Some(e) = encoding {
        font.set("Encoding", e);
    }
    font
}

/// A Type 0 font with Identity-H over a CIDFont of `subtype` with `program` under `key`,
/// and `/CIDToGIDMap` `map` if any, in `p`.
fn type0(
    p: &mut Pdf,
    subtype: &str,
    (key, program): (&str, Vec<u8>),
    map: Option<Object>,
) -> Dictionary {
    let program = p.doc.add_object(Stream::new(Dictionary::new(), program));
    let fd = p.doc.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => "ABCDEF+Test", "Flags" => 4, key => program,
    });
    let mut cid = dictionary! {
        "Type" => "Font", "Subtype" => subtype, "BaseFont" => "ABCDEF+Test",
        "FontDescriptor" => fd, "DW" => 1000,
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"), "Supplement" => 0,
        },
    };
    if let Some(m) = map {
        cid.set("CIDToGIDMap", m);
    }
    let cid = p.doc.add_object(cid);
    dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => "ABCDEF+Test",
        "Encoding" => "Identity-H", "DescendantFonts" => vec![cid.into()],
    }
}

fn file(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FONTS}{name}")).unwrap()
}

fn sans() -> Vec<u8> {
    crate::bundled_face("Liberation Sans").unwrap().to_vec()
}

/// Every code of a simple font, each drawn alone where hayro draws the glyph found.
fn every_simple_code(
    subtype: &str,
    program: (&str, Dictionary, Vec<u8>),
    flags: i64,
    e: Option<Object>,
) {
    let mut p = Pdf::new();
    let font = simple(&mut p, subtype, program, flags, e);
    let codes: Vec<u32> = (1..=255).collect();
    let (hayro, ours) = both(p, font, &codes, false);
    assert_eq!(hayro.len(), codes.len(), "hayro drew {hayro:?}");
    for ((code, h), o) in codes.iter().zip(&hayro).zip(&ours) {
        assert_eq!(h, o, "code {code:#04x}: hayro {h}, LimarePDF {o}");
    }
}

/// An encoding over WinAnsi with differences named in each way hayro reads names.
fn win_ansi_with_differences() -> Option<Object> {
    let names = "Aring g90 uni0416 a.sc nbspace sfthyphen nosuchglyph".split(' ');
    let mut list = vec![Object::Integer(0x80)];
    list.extend(names.map(|n| Object::Name(n.as_bytes().to_vec())));
    Some(Object::Dictionary(dictionary! {
        "Type" => "Encoding", "BaseEncoding" => "WinAnsiEncoding", "Differences" => list,
    }))
}

/// Font `font` in `p`, read for new text.
fn own(p: &Pdf, font: &Dictionary) -> std::result::Result<OwnFont, FontRefusal> {
    OwnFont::read(&p.doc, font, &FontCtx::new(&p.doc, font))
}

/// TrueType or OpenType `sfnt` with each of `changes` made: a table put in under its tag,
/// or (`None`) left out.
fn tables(sfnt: &[u8], changes: &[(&[u8; 4], Option<Vec<u8>>)]) -> Vec<u8> {
    let font = FontRef::new(sfnt).unwrap();
    let mut all: Vec<([u8; 4], Vec<u8>)> = (font.table_directory().table_records().iter())
        .map(|r| {
            let at = r.offset() as usize;
            let table = sfnt[at..at + r.length() as usize].to_vec();
            (r.tag().to_be_bytes(), table)
        })
        .filter(|(tag, _)| !changes.iter().any(|(t, _)| *t == tag))
        .collect();
    for (tag, table) in changes {
        all.extend(table.clone().map(|table| (**tag, table)));
    }
    all.sort();
    let n = all.len() as u16;
    let search = 16 << n.ilog2();
    let mut out = sfnt[..4].to_vec();
    for v in [n, search, n.ilog2() as u16, n * 16 - search] {
        out.extend(v.to_be_bytes());
    }
    let mut data = Vec::new();
    for (tag, table) in &all {
        let at = 12 + 16 * all.len() + data.len();
        out.extend(tag);
        out.extend([0; 4]);
        out.extend((at as u32).to_be_bytes());
        out.extend((table.len() as u32).to_be_bytes());
        data.extend(table);
        data.resize(data.len().next_multiple_of(4), 0);
    }
    out.extend(data);
    out
}

/// Liberation Sans's `post` table with glyphs 5 and 9 both named `dup1`.
fn named_twice() -> Vec<u8> {
    let sans = sans();
    let font = FontRef::new(&sans).unwrap();
    let post = font.table_data(Tag::new(b"post")).unwrap();
    let mut post = post.as_bytes().to_vec();
    // Its own names, each a length and that many bytes, follow the glyphs' indexes.
    let count = usize::from(u16::from_be_bytes([post[32], post[33]]));
    let (mut at, mut names) = (34 + 2 * count, 0u16);
    while at < post.len() {
        at += 1 + usize::from(post[at]);
        names += 1;
    }
    post.extend(b"\x04dup1");
    for gid in [5, 9] {
        let i = 34 + 2 * gid;
        post[i..i + 2].copy_from_slice(&(258 + names).to_be_bytes());
    }
    post
}

/// A `post` table (version 2) for `count` glyphs, naming glyph 2 `B` and glyph 3 `A`
/// (Source Serif's `A` and `B` the other way round) and the others `.notdef`.
fn names_swapped(count: u16) -> Vec<u8> {
    let mut post = vec![0, 2, 0, 0];
    post.resize(32, 0);
    post.extend(count.to_be_bytes());
    for gid in 0..count {
        let i: u16 = match gid {
            2 => 37,
            3 => 36,
            _ => 0,
        };
        post.extend(i.to_be_bytes());
    }
    post
}

/// A `DMAP` table whose (3,1) subtable maps `A` to glyph 37 (Liberation Sans's `B`).
fn dmap() -> Vec<u8> {
    let delta = 37u16.wrapping_sub(0x41);
    let mut t = Vec::new();
    // One subtable, at 12; format 4, with a segment for `A` and the last one, 0xFFFF.
    let header = [0, 1, 3, 1, 0, 12, 4, 32, 0, 4, 4, 1, 0];
    for w in header.into_iter().chain([0x41, 0xFFFF, 0, 0x41, 0xFFFF]) {
        t.extend(u16::to_be_bytes(w));
    }
    for w in [delta, 1, 0, 0] {
        t.extend(w.to_be_bytes());
    }
    t
}

/// Type 1 program `pfa` with its glyph `from` named `to` (as long), in its encoding and
/// among its glyphs, which are encrypted.
fn renamed(pfa: &[u8], from: &str, to: &str) -> Vec<u8> {
    let (from, to) = (format!("/{from} "), format!("/{to} "));
    assert_eq!(from.len(), to.len());
    let rename = |b: &mut [u8]| {
        while let Some(i) = b.windows(from.len()).position(|w| w == from.as_bytes()) {
            b[i..i + to.len()].copy_from_slice(to.as_bytes());
        }
    };
    let find = |what: &[u8]| pfa.windows(what.len()).position(|w| w == what).unwrap();
    let (start, end) = (find(b"eexec") + 6, find(&[b'0'; 64]));
    // eexec encryption: each byte with a key from the encrypted bytes before it.
    let crypt = |data: &[u8], decrypt: bool| -> Vec<u8> {
        let mut r: u16 = 55665;
        (data.iter())
            .map(|&b| {
                let out = b ^ (r >> 8) as u8;
                let cipher = if decrypt { b } else { out };
                r = (u16::from(cipher).wrapping_add(r))
                    .wrapping_mul(52845)
                    .wrapping_add(22719);
                out
            })
            .collect()
    };
    let mut out = pfa[..start].to_vec();
    rename(&mut out);
    let mut plain = crypt(&pfa[start..end], true);
    rename(&mut plain);
    out.extend(crypt(&plain, false));
    out.extend(&pfa[end..]);
    out
}

#[test]
fn simple_fonts_find_each_code_s_glyph_as_hayro_draws_it() {
    let ttf = |data| ("FontFile2", Dictionary::new(), data);
    let win = || Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    let mac = || Some(Object::Name(b"MacRomanEncoding".to_vec()));
    // TrueType, nonsymbolic: by the encoding's names, through (3,1) then (1,0) cmaps.
    every_simple_code("TrueType", ttf(sans()), 32, win());
    every_simple_code("TrueType", ttf(sans()), 32, mac());
    every_simple_code("TrueType", ttf(sans()), 32, win_ansi_with_differences());
    every_simple_code("TrueType", ttf(sans()), 32, None);
    // Symbolic, or with a flag the specification doesn't define: by code.
    every_simple_code("TrueType", ttf(sans()), 4, win());
    every_simple_code("TrueType", ttf(sans()), 32 | 16, win());
    every_simple_code("TrueType", ttf(file("LimareSymbolic.ttf")), 4, None);
    // CFF outlines in /FontFile2: by name in its charset.
    every_simple_code("TrueType", ttf(file("SourceSerif4-Regular.otf")), 32, win());
    // Bare CFF and Type 1: their own encoding, or the PDF's names.
    let type1c = || dictionary! { "Subtype" => "Type1C" };
    let cff = || ("FontFile3", type1c(), file("LimareOwnEncoding.cff"));
    every_simple_code("Type1", cff(), 4, None);
    every_simple_code("Type1", cff(), 4, win_ansi_with_differences());
    let pfa = file("LimareOwnEncoding.pfa");
    let lengths = dictionary! { "Length1" => pfa.len() as i64, "Length2" => 0, "Length3" => 0 };
    every_simple_code("Type1", ("FontFile", lengths.clone(), pfa.clone()), 4, None);
    let named = win_ansi_with_differences();
    every_simple_code("Type1", ("FontFile", lengths, pfa), 4, named);
}

#[test]
fn cid_fonts_find_each_cid_s_glyph_as_hayro_draws_it() {
    let codes: Vec<u32> = (1..=700).collect();
    let check = |subtype: &str, program: (&str, Vec<u8>), map: Option<Object>| {
        let mut p = Pdf::new();
        let font = type0(&mut p, subtype, program, map);
        let (hayro, ours) = both(p, font, &codes, true);
        assert_eq!(hayro.len(), codes.len());
        for ((code, h), o) in codes.iter().zip(&hayro).zip(&ours) {
            assert_eq!(h, o, "CID {code}: hayro draws {h}, LimarePDF finds {o}");
        }
    };
    let identity = || Some(Object::Name(b"Identity".to_vec()));
    check("CIDFontType2", ("FontFile2", sans()), identity());
    check("CIDFontType2", ("FontFile2", sans()), None);
    // A map from CIDs to glyphs, here backwards from 2047.
    let mut p = Pdf::new();
    let gids: Vec<u8> = (0..2048u16).rev().flat_map(|g| g.to_be_bytes()).collect();
    let map = p.doc.add_object(Stream::new(Dictionary::new(), gids));
    let map = Some(map.into());
    let font = type0(&mut p, "CIDFontType2", ("FontFile2", sans()), map);
    let (hayro, ours) = both(p, font, &codes, true);
    assert_eq!(hayro, ours);
    let otf = file("SourceSerif4-Regular.otf");
    check("CIDFontType0", ("FontFile3", otf), None);
}

/// hayro reads a Type 1 font's program by what it turns out to be, whichever of
/// `/FontFile3` and `/FontFile` holds it, OpenType too: its glyphs by name, and by its
/// `CFF ` table's encoding where the PDF gives none (none for TrueType outlines).
#[test]
fn a_type1_font_s_program_is_read_by_what_it_turns_out_to_be() {
    let win = || Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    let opentype = || dictionary! { "Subtype" => "OpenType" };
    for program in [sans(), file("SourceSerif4-Regular.otf")] {
        let ff3 = || ("FontFile3", opentype(), program.clone());
        every_simple_code("Type1", ff3(), 4, None);
        every_simple_code("Type1", ff3(), 32, win_ansi_with_differences());
        let ff = ("FontFile", Dictionary::new(), program.clone());
        every_simple_code("Type1", ff, 32, win());
    }
    let cff = file("LimareOwnEncoding.cff");
    every_simple_code("Type1", ("FontFile", Dictionary::new(), cff), 4, None);
}

/// A font hayro draws in a standard face, not in its program, takes no new text: a
/// TrueType font whose program isn't TrueType or OpenType in `/FontFile2`, a Type 1 font
/// whose program is only there, and a font of no subtype hayro knows.
#[test]
fn fonts_hayro_draws_in_a_standard_face_take_no_text() {
    let otf = file("SourceSerif4-Regular.otf");
    let pfa = file("LimareOwnEncoding.pfa");
    let cases = [
        ("TrueType", "FontFile3", otf.clone()),
        ("TrueType", "FontFile3", file("LimareOwnEncoding.cff")),
        // OpenType without `maxp`, read as its `CFF ` table.
        ("TrueType", "FontFile2", tables(&otf, &[(b"maxp", None)])),
        ("Type1", "FontFile2", sans()),
        ("Foo", "FontFile", pfa.clone()),
        ("", "FontFile", pfa),
    ];
    let taken: Vec<_> = (cases.into_iter())
        .filter_map(|(subtype, key, program)| {
            let mut p = Pdf::new();
            let mut font = simple(&mut p, subtype, (key, Dictionary::new(), program), 32, None);
            if subtype.is_empty() {
                font.remove(b"Subtype");
            }
            let refused = own(&p, &font).err() == Some(FontRefusal::Unreadable);
            (!refused).then_some((subtype, key))
        })
        .collect();
    assert_eq!(taken, []);
}

/// Of glyphs `post` gives one name, hayro finds the first by it.
#[test]
fn a_name_post_gives_twice_finds_the_first_glyph() {
    let sans = tables(&sans(), &[(b"post", Some(named_twice()))]);
    let list = vec![Object::Integer(0x80), Object::Name(b"dup1".to_vec())];
    let encoding = Some(Object::Dictionary(dictionary! {
        "Type" => "Encoding", "BaseEncoding" => "WinAnsiEncoding", "Differences" => list,
    }));
    let ttf = ("FontFile2", Dictionary::new(), sans);
    every_simple_code("TrueType", ttf, 32, encoding);
}

/// hayro finds an OpenType program's glyph names in its `post` table before its `CFF `
/// table.
#[test]
fn opentype_names_are_found_in_post_before_cff() {
    let otf = file("SourceSerif4-Regular.otf");
    let swapped = tables(&otf, &[(b"post", Some(names_swapped(1464)))]);
    let win = || Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    let ttf = ("FontFile2", Dictionary::new(), swapped.clone());
    every_simple_code("TrueType", ttf, 32, win());
    let opentype = dictionary! { "Subtype" => "OpenType" };
    every_simple_code("Type1", ("FontFile3", opentype, swapped), 32, win());
}

/// OpenType without a `maxp` table, which tells its number of glyphs, is read as its
/// `CFF ` table, whose glyphs then take new text.
#[test]
fn opentype_without_maxp_is_read_as_its_cff_table() {
    let otf = tables(&file("SourceSerif4-Regular.otf"), &[(b"maxp", None)]);
    let win = || Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    let opentype = dictionary! { "Subtype" => "OpenType" };
    let ff3 = || ("FontFile3", opentype.clone(), otf.clone());
    every_simple_code("Type1", ff3(), 32, win());
    let mut p = Pdf::new();
    let mut font = simple(&mut p, "Type1", ff3(), 32, win());
    font.set("FirstChar", 65);
    font.set("LastChar", 65);
    font.set("Widths", vec![Object::Integer(664)]);
    let read = own(&p, &font).ok().unwrap();
    assert_eq!(read.check('A'), Ok(vec![(0x41, GlyphId::new(2))]));
    // A CID font, whose CIDs are then the CFF program's glyphs.
    let mut p = Pdf::new();
    let font = type0(&mut p, "CIDFontType0", ("FontFile3", otf), None);
    let descendant = (font.get(b"DescendantFonts").unwrap().as_array().unwrap()[0])
        .as_reference()
        .unwrap();
    let widths = vec![Object::Integer(2), vec![Object::Integer(664)].into()];
    let descendant = p.doc.get_dictionary_mut(descendant).unwrap();
    descendant.set("W", widths);
    let read = own(&p, &font).ok().unwrap();
    assert_eq!(read.check('A'), Ok(vec![(2, GlyphId::new(2))]));
    let codes: Vec<u32> = (1..=700).collect();
    let (hayro, ours) = both(p, font, &codes, true);
    assert_eq!(hayro, ours);
}

/// hayro finds a Type 1 program's glyphs for `nbspace` and `sfthyphen` also by `space`
/// and `hyphen`.
#[test]
fn a_type1_program_s_space_and_hyphen_stand_in_for_nbspace_and_sfthyphen() {
    let pfa = renamed(&file("LimareOwnEncoding.pfa"), "endash", "hyphen");
    let lengths = dictionary! { "Length1" => pfa.len() as i64, "Length2" => 0, "Length3" => 0 };
    let ff = || ("FontFile", lengths.clone(), pfa.clone());
    let win = Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    every_simple_code("Type1", ff(), 4, win);
    every_simple_code("Type1", ff(), 4, win_ansi_with_differences());
}

/// A `DMAP` table maps characters before the `cmap` table does.
#[test]
fn a_dmap_table_maps_characters_before_cmap() {
    let sans = tables(&sans(), &[(b"DMAP", Some(dmap()))]);
    let win = Some(Object::Name(b"WinAnsiEncoding".to_vec()));
    every_simple_code("TrueType", ("FontFile2", Dictionary::new(), sans), 32, win);
}

/// hayro reads a `/CIDToGIDMap` stream's first 65,536 glyphs, however long it is.
#[test]
fn a_cid_to_gid_map_gives_the_first_65536_cids_their_glyphs() {
    let codes: Vec<u32> = (1..=700).collect();
    let mapped = |gids: Vec<u16>| {
        let mut p = Pdf::new();
        let gids: Vec<u8> = gids.into_iter().flat_map(u16::to_be_bytes).collect();
        let map = p.doc.add_object(Stream::new(Dictionary::new(), gids));
        let map = Some(map.into());
        let font = type0(&mut p, "CIDFontType2", ("FontFile2", sans()), map);
        let (hayro, ours) = both(p, font, &codes, true);
        assert_eq!(hayro, ours);
    };
    // More glyphs than CIDs: the rest aren't read.
    mapped((0..=0xFFFF).chain((0..700).map(|g| 700 - g)).collect());
    // Over 1 MiB of glyphs.
    let zeros = std::iter::repeat_n(0, 600_000);
    mapped((0..2048).rev().chain(zeros).collect());
}

#[test]
fn flags_say_nonsymbolic_as_hayro_reads_them() {
    assert!(nonsymbolic(Some(32)));
    assert!(nonsymbolic(Some(32 | 2 | 1 << 18)));
    assert!(!nonsymbolic(Some(4)));
    assert!(!nonsymbolic(None));
    // A flag the specification doesn't define leaves hayro's flags unread: symbolic.
    assert!(!nonsymbolic(Some(32 | 16)));
    assert!(!nonsymbolic(Some(-1)));
}

#[test]
fn glyph_names_give_a_truetype_cmap_s_character_as_hayro_reads_them() {
    assert_eq!(name_char("A"), Some('A'));
    assert_eq!(name_char("uni00E9"), Some('é'));
    assert_eq!(name_char("u1F600"), Some('😀'));
    // Unlike LimarePDF's reading of names, no suffix is left out.
    assert_eq!(name_char("a.sc"), None);
    assert_eq!(name_char("unixyz"), None);
}

/// The box around everything a pen draws.
#[derive(Default)]
struct Bounds(Option<[f32; 4]>);

impl Bounds {
    fn add(&mut self, x: f32, y: f32) {
        let b = self.0.get_or_insert([x, y, x, y]);
        *b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
    }
}

impl OutlinePen for Bounds {
    fn move_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.add(x, y);
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.add(a, b);
        self.add(x, y);
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.add(a, b);
        self.add(c, d);
        self.add(x, y);
    }
    fn close(&mut self) {}
}

/// A character's width in the PDF: 1% more than the program's, which the checks allow.
fn pdf_width(c: char) -> f32 {
    crate::text_width(&c.to_string(), 1000.0) * 1.01
}

/// A blank page showing "Walrus" in Liberation Sans with `/Encoding` `encoding`, its
/// printable ASCII's widths given, with each of `changes` made to the font.
fn walrus(encoding: Object, changes: &[(&str, Object)]) -> Pdf {
    let mut p = Pdf::new();
    p.insert_blank(0, 300.0, 200.0).unwrap();
    let program = ("FontFile2", Dictionary::new(), sans());
    let mut font = simple(&mut p, "TrueType", program, 32, Some(encoding));
    let widths: Vec<Object> = (32u8..=126).map(|b| pdf_width(b as char).into()).collect();
    font.set("FirstChar", 32);
    font.set("LastChar", 126);
    font.set("Widths", widths);
    for (key, value) in changes {
        font.set(*key, value.clone());
    }
    let font = p.doc.add_object(font);
    let content = b"BT /F1 10 Tf 10 100 Td (Walrus) Tj ET".to_vec();
    let s = p.doc.add_object(Stream::new(Dictionary::new(), content));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", s);
    d.set(
        "Resources",
        dictionary! { "Font" => dictionary! { "F1" => font } },
    );
    p
}

/// A line's preview font holds the characters the font can write, each drawn as the
/// program draws its glyph, at the PDF's width, and nothing the font has no code for.
#[test]
fn a_preview_font_draws_the_program_s_glyphs_at_the_pdf_s_widths() {
    let p = walrus("WinAnsiEncoding".into(), &[]);
    let fonts = p.line_fonts(0, 0).unwrap();
    let bytes = fonts[0].preview().unwrap();
    let preview = FontRef::new(&bytes).unwrap();
    let sans = sans();
    let program = FontRef::new(&sans).unwrap();
    let unscaled = preview.glyph_metrics(Size::unscaled(), LocationRef::default());
    for c in ['W', 'a', 'z', '!', '7'] {
        let gid = preview.charmap().map(c).unwrap_or_else(|| panic!("{c}"));
        let want = Some(pdf_width(c).round());
        assert_eq!(unscaled.advance_width(gid), want, "{c}");
        let drawn = |f: &FontRef, gid, size| {
            let mut b = Bounds::default();
            let at = DrawSettings::unhinted(size, LocationRef::default());
            let outline = f.outline_glyphs().get(gid).unwrap();
            outline.draw(at, &mut b).unwrap();
            b.0.unwrap()
        };
        let at = program.charmap().map(c).unwrap();
        let own = drawn(&program, at, Size::new(1000.0));
        let shown = drawn(&preview, gid, Size::unscaled());
        for (a, b) in own.iter().zip(shown) {
            assert!((a - b).abs() <= 1.5, "{c}: {own:?} vs {shown:?}");
        }
    }
    assert_eq!(preview.charmap().map('Ω'), None);
    // One font on lines showing the same codes has one preview.
    let again = p.line_fonts(0, 0).unwrap();
    assert_eq!(fonts[0].preview_key(), again[0].preview_key());
}

/// Names in `/Differences` from a code past any number are at no code, and the names
/// after the next number are read as ever (PB-136). Before, the next name's code
/// overflowed, which stopped reading the line's font.
#[test]
fn differences_from_a_code_past_any_number_are_at_no_code() {
    let name = |n: &str| Object::Name(n.as_bytes().to_vec());
    let list = vec![
        Object::Real(1e30),
        name("a"),
        name("l"),
        87.into(),
        name("W"),
    ];
    let encoding = dictionary! {
        "Type" => "Encoding", "BaseEncoding" => "WinAnsiEncoding", "Differences" => list,
    };
    let p = walrus(encoding.into(), &[]);
    let fonts = p.line_fonts(0, 0).unwrap();
    assert_eq!(fonts[0].refused(), None);
    assert_eq!(fonts[0].code('a'), Ok(vec![b'a']));
    assert_eq!(fonts[0].code('W'), Ok(vec![b'W']));
}

/// A `/LastChar` past any number gives the widths from `/FirstChar` to the end of
/// `/Widths` (PB-136). Before, counting them overflowed, which stopped reading the
/// line's font.
#[test]
fn a_last_char_past_any_number_gives_every_width() {
    let p = walrus(
        "WinAnsiEncoding".into(),
        &[("LastChar", Object::Real(1e30))],
    );
    let fonts = p.line_fonts(0, 0).unwrap();
    assert_eq!(fonts[0].refused(), None);
    assert_eq!(fonts[0].code('W'), Ok(vec![b'W']));
    assert_eq!(fonts[0].advance('W'), Some(pdf_width('W')));
}
