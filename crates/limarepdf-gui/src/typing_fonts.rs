//! Fonts for text being typed on the page, so it shows in the look it will have (the
//! word-processor design, section 4).
//!
//! New text and lines written anew are in one of the 12 standard fonts, drawn here in the
//! bundled Liberation fonts, which have the widths of Helvetica, Times and Courier; each face
//! is unpacked (core stores them compressed) and loaded the first time it is needed. A line
//! that keeps its own embedded font is drawn in that font's own glyphs, in a small font core
//! makes of them with the PDF's widths ([`LineFont::preview`], made on another thread),
//! falling back to the Liberation face of its kind for what it lacks; a font the PDF doesn't
//! hold is drawn in the face LimarePDF's pages draw it in once kept ([`LineFont::stand_in`],
//! ENH-25): the Liberation face of the standard font the renderer takes for it, or for a CID
//! font the installed font it finds (loaded the first time it is needed). A line whose fonts
//! aren't read yet is drawn in the installed font of its font's name, else the Liberation
//! face of its kind by the name. Inter is the last resort, and the stand-in while a font
//! loads, and every family falls back to Inter for characters its font lacks.
//!
//! Text in an installed family (the Unicode text design, section 7) is drawn in the
//! family's font file, at the weight chosen when it is a variable font ([`coords`]); the
//! font list draws each family's name in it ([`preview`]).

use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::{self, FontData, FontFamily};
use limarepdf_core::render::InstalledFonts;
use limarepdf_core::{
    bundled_face, liberation, FaceFile, FontChoice, FontSource, InstalledQuery, LineFont, StandIn,
};
use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The bundled face for a standard font: Helvetica is Liberation Sans, and so on. The faces
/// are core's (`LIBERATION`, `bundled_face`), which embeds them in PDFs.
fn face(f: FontChoice) -> &'static str {
    liberation(f)
}

fn named(name: &str) -> FontFamily {
    FontFamily::Name(name.into())
}

/// What text being typed will be written in.
#[derive(Clone, Copy, Debug)]
pub enum Wanted<'a> {
    /// A standard font or an installed family's face: new text, and lines written anew.
    Standard(FontChoice),
    /// A line that keeps its own font, by the name the document gives it ("Arial,Bold"),
    /// and the font itself when it is known ([`limarepdf_core::Pdf::line_fonts`]).
    Kept(&'a str, Option<&'a LineFont>),
}

/// A font to draw with.
#[derive(Clone, Debug, PartialEq)]
enum Candidate {
    /// A PDF font's own glyphs, in a font core makes of them ([`LineFont::preview`]).
    Preview(Own),
    /// An installed font, by a PDF font name.
    Installed(String),
    /// The installed font the pages draw a CID font the PDF doesn't hold in, by the
    /// renderer's question for it.
    Found(InstalledQuery),
    /// An installed family's font file, and the face's index in it.
    File(FontSource, u32),
    /// A bundled Liberation face, a family of its own named as in core's `LIBERATION`.
    Bundled(&'static str),
    Inter,
}

/// A PDF font whose own glyphs are drawn ([`Candidate::Preview`]): what tells its preview
/// font from others ([`LineFont::preview_key`]), the font, and the bundled face of its kind,
/// which draws what its preview lacks.
#[derive(Clone, Debug)]
struct Own(u64, LineFont, &'static str);

impl PartialEq for Own {
    fn eq(&self, other: &Self) -> bool {
        (self.0, self.2) == (other.0, other.2)
    }
}

/// The fonts to try, best first.
fn candidates(w: Wanted) -> Vec<Candidate> {
    let (mut out, f) = match w {
        Wanted::Standard(f) => {
            let file = f
                .typeface()
                .and_then(|t| t.face(f.bold, f.italic).cloned())
                .map(|file| Candidate::File(file.source, file.index));
            (file.into_iter().collect(), f.standard())
        }
        Wanted::Kept(name, font) => match font.and_then(LineFont::stand_in) {
            // A font the PDF doesn't hold: the face the pages draw it in (ENH-25).
            Some(StandIn::Installed(q, f)) => (vec![Candidate::Found(q.clone())], *f),
            Some(StandIn::Standard(f)) => (Vec::new(), *f),
            None => {
                let f = FontChoice::from_name(name);
                let own =
                    font.and_then(|font| Some(Own(font.preview_key()?, font.clone(), face(f))));
                let mut out: Vec<Candidate> = own.map(Candidate::Preview).into_iter().collect();
                out.push(Candidate::Installed(name.to_string()));
                (out, f)
            }
        },
    };
    // The bundled face is always there, ready a frame or two after it is first asked for:
    // Inter meanwhile, rather than loading an installed font that would soon go unused.
    out.push(Candidate::Bundled(face(f)));
    out.push(Candidate::Inter);
    out
}

/// The family of the first candidate that is ready to draw with. `ready` may start
/// loading an installed font, which is then ready in a later frame.
fn pick(w: Wanted, mut ready: impl FnMut(&Candidate) -> bool) -> FontFamily {
    match candidates(w).into_iter().find(|c| ready(c)) {
        Some(Candidate::Preview(own)) => named(&preview_key(own.0)),
        Some(Candidate::Installed(name)) => named(&installed_key(&name)),
        Some(Candidate::Found(q)) => named(&found_key(&q)),
        Some(Candidate::File(source, index)) => named(&file_key(&source, index)),
        Some(Candidate::Bundled(name)) => named(name),
        Some(Candidate::Inter) | None => FontFamily::Proportional,
    }
}

/// The egui font family to draw text being typed in.
pub fn family(ctx: &egui::Context, w: Wanted) -> FontFamily {
    pick(w, |c| match c {
        Candidate::Preview(Own(key, font, face)) => {
            // Its own glyphs, made on another thread; the face of its kind, for what they
            // lack, loaded too.
            bundled(ctx, face);
            let font = font.clone();
            let fetch = move || Some((Cow::Owned(font.preview()?), 0));
            loaded(ctx, &preview_key(*key), &[face], None, fetch)
        }
        Candidate::Installed(name) => loaded(ctx, &installed_key(name), &[], None, {
            let name = name.clone();
            move || {
                let f = InstalledFonts::system().named(&name)?;
                Some((Cow::Owned(f.data.as_ref().as_ref().to_vec()), f.index))
            }
        }),
        Candidate::Found(q) => loaded(ctx, &found_key(q), &[], None, {
            let q = q.clone();
            move || {
                let f = q.find(InstalledFonts::system())?;
                Some((Cow::Owned(f.data.as_ref().as_ref().to_vec()), f.index))
            }
        }),
        Candidate::File(source, index) => file(ctx, source, *index, None),
        Candidate::Bundled(name) => bundled(ctx, name),
        Candidate::Inter => true,
    })
}

/// Whether the bundled face `name` is ready to draw with; the first question starts
/// unpacking it.
fn bundled(ctx: &egui::Context, name: &'static str) -> bool {
    loaded(ctx, name, &[], None, move || {
        Some((Cow::Borrowed(bundled_face(name)?), 0))
    })
}

/// The variation settings to draw text in `w` with: the weight of a variable font, as it
/// will be embedded; none for others (drawing ignores settings a font has no axis for, so
/// text drawn in a stand-in while the font loads is unchanged).
pub fn coords(w: Wanted) -> VariationCoords {
    let Wanted::Standard(f) = w else {
        return VariationCoords::default();
    };
    let face = f.typeface().and_then(|t| t.face(f.bold, f.italic).cloned());
    VariationCoords::new(face.into_iter().flat_map(|face| face.coords))
}

/// Largest font file loaded only to draw a family's name in the font list: Chinese,
/// Japanese and Korean fonts run to tens of megabytes, and their names show in the
/// interface font instead.
const MAX_PREVIEW: u64 = 4 << 20;

/// The egui font family to draw a family's name in for the font list, from the face
/// `face`; `None` until it is loaded (the first question starts loading it), or when the
/// font is too large to load only for that.
pub fn preview(ctx: &egui::Context, face: &FaceFile) -> Option<FontFamily> {
    file(ctx, &face.source, face.index, Some(MAX_PREVIEW))
        .then(|| named(&file_key(&face.source, face.index)))
}

fn has(ctx: &egui::Context, family: &FontFamily) -> bool {
    ctx.fonts(|f| f.definitions().families.contains_key(family))
}

/// The egui name of an installed font, by the PDF font name it was found for.
fn installed_key(name: &str) -> String {
    format!("installed {name}")
}

/// The egui name of the installed font found for a CID font the PDF doesn't hold, by the
/// question it was found for.
fn found_key(q: &InstalledQuery) -> String {
    format!("found {}", q.key())
}

/// The egui name of a PDF font's preview font, by its key ([`LineFont::preview_key`]).
fn preview_key(key: u64) -> String {
    format!("preview {key:016x}")
}

/// The egui name of a font file's face.
fn file_key(source: &FontSource, index: u32) -> String {
    format!("file {source}#{index}")
}

/// Whether the face at `index` in the font file `source` is ready to draw with; the first
/// question starts loading it. With `max`, a larger file isn't loaded.
fn file(ctx: &egui::Context, source: &FontSource, index: u32, max: Option<u64>) -> bool {
    let source = source.clone();
    loaded(ctx, &file_key(&source, index), &[], max, move || {
        if max.is_some_and(|max| source.size().map_or(true, |size| size > max)) {
            return None;
        }
        Some((source.bytes().ok()?, index))
    })
}

/// Fonts loaded, by egui name, kept in the context's memory.
#[derive(Clone, Default)]
struct Loads(Arc<Mutex<HashMap<String, Load>>>);

enum Load {
    /// Being looked for or read on another thread: the first search reads every installed
    /// font.
    Looking,
    /// Found; `sent` once handed to egui, which adds it at the start of the next frame.
    /// `then` names the fonts it falls back to before Inter, once they are loaded. An
    /// `interface` font is one every font of the interface falls back to as well
    /// ([`interface_fallback`]).
    Found {
        data: Arc<FontData>,
        sent: bool,
        then: Vec<String>,
        interface: bool,
    },
    /// Not installed, or not read: too large, when `limited`, which a question without a
    /// limit asks again.
    Missing { limited: bool },
}

/// Whether the font egui knows as `key` is ready to draw with; the first question starts
/// `fetch` (its bytes and index) on another thread. It falls back to the fonts `then` once
/// they are loaded, then to Inter. `max` says whether the question had a size limit.
fn loaded(
    ctx: &egui::Context,
    key: &str,
    then: &[&str],
    max: Option<u64>,
    fetch: impl FnOnce() -> Option<(Cow<'static, [u8]>, u32)> + Send + 'static,
) -> bool {
    if has(ctx, &named(key)) {
        return true;
    }
    let loads = loads(ctx);
    let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
    let start = match l.get(key) {
        None => true,
        Some(Load::Missing { limited: true }) => max.is_none(),
        _ => false,
    };
    match l.get(key) {
        _ if start => {
            l.insert(key.to_string(), Load::Looking);
            let (loads, ctx, key) = (loads.clone(), ctx.clone(), key.to_string());
            let then: Vec<String> = then.iter().map(|n| n.to_string()).collect();
            std::thread::spawn(move || {
                let load = match fetch() {
                    Some((bytes, index)) => {
                        let data = match bytes {
                            Cow::Borrowed(b) => FontData::from_static(b),
                            Cow::Owned(v) => FontData::from_owned(v),
                        };
                        Load::Found {
                            data: Arc::new(FontData { index, ..data }),
                            sent: false,
                            then,
                            interface: false,
                        }
                    }
                    None => Load::Missing {
                        limited: max.is_some(),
                    },
                };
                let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
                arrived(&mut l, key, load);
                drop(l);
                ctx.request_repaint();
            });
        }
        Some(Load::Found { sent: false, .. }) => {
            let defs = install(ctx, &mut l);
            drop(l);
            ctx.set_fonts(defs);
        }
        _ => {}
    }
    false
}

/// Puts `load`, just read, in `l` as `key`. Typing and the interface's fallback
/// ([`interface_fallback`]) can read one face at once: what the other read arrived with
/// stays, so it is the interface's if either says so, and falls back to what typing asked.
fn arrived(l: &mut HashMap<String, Load>, key: String, mut load: Load) {
    if let (
        Load::Found {
            then, interface, ..
        },
        Some(Load::Found {
            then: had,
            interface: was,
            ..
        }),
    ) = (&mut load, l.get(&key))
    {
        *interface |= *was;
        if then.is_empty() {
            *then = had.clone();
        }
    }
    l.insert(key, load);
}

/// The fonts loaded so far, by egui name, kept in the context's memory.
fn loads(ctx: &egui::Context) -> Arc<Mutex<HashMap<String, Load>>> {
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Loads>(egui::Id::unique("typing fonts"))
            .0
            .clone()
    })
}

/// egui's fonts with every font found so far (`l`) in, so two arriving in one frame both
/// stay: each with a family of its own, which falls back to what it names that is in, then
/// to the interface's fonts; and each the interface falls back to at the end of every
/// family. Marks them handed to egui.
fn install(ctx: &egui::Context, l: &mut HashMap<String, Load>) -> egui::FontDefinitions {
    let mut defs = ctx.fonts(|f| f.definitions().clone());
    let fallback = defs.families[&FontFamily::Proportional].clone();
    for (key, load) in l.iter_mut() {
        if let Load::Found { data, sent, .. } = load {
            defs.font_data.insert(key.clone(), data.clone());
            *sent = true;
        }
    }
    for (key, load) in l.iter() {
        if let Load::Found { then, .. } = load {
            let then = then.iter().filter(|n| defs.font_data.contains_key(*n));
            let mut list = vec![key.clone()];
            list.extend(then.cloned());
            let rest: Vec<String> = (fallback.iter())
                .filter(|n| !list.contains(n))
                .cloned()
                .collect();
            list.extend(rest);
            defs.families.insert(named(key), list);
        }
    }
    for (key, load) in l.iter() {
        if let Load::Found {
            interface: true, ..
        } = load
        {
            for list in defs.families.values_mut() {
                if !list.contains(key) {
                    list.push(key.clone());
                }
            }
        }
    }
    defs
}

/// Where finding the fonts the interface falls back to is noted among the loads.
const INTERFACE: &str = "interface fallback";

/// Characters the interface's own fonts lack, whose installed fonts it falls back to
/// (ENH-33): Chinese, Japanese and Korean, and an emoji.
const SAMPLES: &str = "漢あ한😀";

/// Largest font file read for the interface to fall back to: collections of every weight
/// of a Chinese, Japanese and Korean family run past a hundred megabytes, and the
/// interface then shows boxes for what they would draw.
const MAX_INTERFACE: u64 = 64 << 20;

/// Interface text falls back to installed fonts for what Inter and egui's own fonts can't
/// draw (ENH-33): the first call starts finding, on another thread, the faces LimarePDF
/// writes Chinese, Japanese and Korean text and an emoji in
/// ([`limarepdf_core::fallback_faces`]); each is added at the end of every font of the
/// interface once read, and serves typing in that face too. Called each frame.
pub fn interface_fallback(ctx: &egui::Context) {
    let loads = loads(ctx);
    let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
    if !l.contains_key(INTERFACE) {
        l.insert(INTERFACE.into(), Load::Looking);
        let (loads, ctx) = (loads.clone(), ctx.clone());
        std::thread::spawn(move || {
            for face in limarepdf_core::fallback_faces(SAMPLES) {
                let key = file_key(&face.source, face.index);
                {
                    // Already loaded for typing: the interface falls back to it too.
                    let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(Load::Found {
                        interface, sent, ..
                    }) = l.get_mut(&key)
                    {
                        (*interface, *sent) = (true, false);
                        continue;
                    }
                }
                let small = (face.source.size()).is_ok_and(|size| size <= MAX_INTERFACE);
                let Some(bytes) = small.then(|| face.source.bytes().ok()).flatten() else {
                    continue;
                };
                let data = match bytes {
                    Cow::Borrowed(b) => FontData::from_static(b),
                    Cow::Owned(v) => FontData::from_owned(v),
                };
                let data = FontData {
                    index: face.index,
                    ..data
                };
                let found = Load::Found {
                    data: Arc::new(data),
                    sent: false,
                    then: Vec::new(),
                    interface: true,
                };
                let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
                arrived(&mut l, key, found);
            }
            let done = Load::Missing { limited: false };
            (loads.lock().unwrap_or_else(|e| e.into_inner())).insert(INTERFACE.into(), done);
            ctx.request_repaint();
        });
        return;
    }
    if l.values()
        .any(|v| matches!(v, Load::Found { sent: false, .. }))
    {
        let defs = install(ctx, &mut l);
        drop(l);
        ctx.set_fonts(defs);
    }
}

/// For tests: the fonts text in the PDF font `name` is drawn in, the installed font of its
/// name and the bundled face of its kind, held back as if still being read on another
/// thread, so that text is drawn in Inter, as on a busy computer before they are in.
#[cfg(test)]
pub fn hold(ctx: &egui::Context, name: &str) {
    let loads = loads(ctx);
    let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
    let bundled = face(FontChoice::from_name(name)).to_string();
    for key in [installed_key(name), bundled] {
        l.insert(key, Load::Looking);
    }
}

/// For tests: the fonts [`hold`] held back for the PDF font `name` let in, read on another
/// thread the next time text in them is drawn.
#[cfg(test)]
pub fn let_in(ctx: &egui::Context, name: &str) {
    let loads = loads(ctx);
    let mut l = loads.lock().unwrap_or_else(|e| e.into_inner());
    let bundled = face(FontChoice::from_name(name)).to_string();
    for key in [installed_key(name), bundled] {
        if matches!(l.get(&key), Some(Load::Looking)) {
            l.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests;
