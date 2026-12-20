//! Files attached to comments (#245): a file attachment (`/FileAttachment`) holds a file
//! specification (`/FS`) whose `/EF` embeds the file, shown on the page as an icon.
//!
//! Reading one ([`Pdf::file_spec`]) reads its name, size and description, never the file;
//! the file is decoded only when asked for ([`Pdf::attached_file`]), and refused past
//! [`MAX_ATTACHED`] however small it is stored. A name read from a file is made safe to save
//! ([`safe_file_name`]). Written so that the document's own attached files (#265) can use
//! them too.

use crate::annot_ap::NOTE_SIZE;
use crate::annot_write::{pdf_now, set_text};
use crate::budget::{TooComplex, Work};
use crate::doc::encode_text;
use crate::form_ap::nums;
use crate::matrix as mx;
use crate::{Pdf, Result};
use anyhow::{anyhow, bail};
use lopdf::{dictionary, DecompressError, Dictionary, Object, ObjectId, Stream, StringFormat};

/// The largest file LimarePDF attaches or opens: 256 MB.
pub const MAX_ATTACHED: u64 = 256 * 1024 * 1024;

/// Most bytes of a name kept when it is made safe ([`safe_file_name`]).
const MAX_NAME: usize = 200;

/// Most bytes of an extension kept whole when a long name is shortened.
const MAX_EXTENSION: usize = 16;

/// Characters Windows refuses in a file's name.
const REFUSED: [char; 9] = ['<', '>', ':', '"', '/', '\\', '|', '?', '*'];

/// Names Windows keeps for its devices, whatever their extension.
const DEVICES: [&str; 30] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "COM¹", "COM²", "COM³", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9", "LPT¹", "LPT²", "LPT³", "CONIN$", "CONOUT$",
];

/// An attachment's flags (`/F`), a note's: printed, and kept at its size and upright by
/// viewers that zoom and turn notes themselves.
const FLAGS: i64 = 4 | 8 | 16;

/// The refusal of a file larger than [`MAX_ATTACHED`].
const TOO_LARGE: &str = "larger than 256 MB, more than LimarePDF";

/// A file attachment's icon (`/Name`), as Acrobat offers them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AttachIcon {
    PushPin,
    Paperclip,
    Graph,
    Tag,
}

impl AttachIcon {
    /// Every icon, in the order Acrobat offers them.
    pub const ALL: [Self; 4] = [Self::PushPin, Self::Paperclip, Self::Graph, Self::Tag];

    /// Its name, as the file writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::PushPin => "PushPin",
            Self::Paperclip => "Paperclip",
            Self::Graph => "Graph",
            Self::Tag => "Tag",
        }
    }

    /// A label for people: "Push pin".
    pub fn label(self) -> &'static str {
        match self {
            Self::PushPin => "Push pin",
            Self::Paperclip => "Paperclip",
            Self::Graph => "Graph",
            Self::Tag => "Tag",
        }
    }

    /// The icon shown for a file's `/Name` `name`, as it is drawn: GraphPushPin and
    /// PaperclipTag, older names, are Graph and Paperclip; a name not known is the push pin.
    pub fn of(name: &str) -> Self {
        match name {
            "Paperclip" | "PaperclipTag" => Self::Paperclip,
            "Graph" | "GraphPushPin" => Self::Graph,
            "Tag" => Self::Tag,
            _ => Self::PushPin,
        }
    }
}

/// A file attached to a comment, as its file specification says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttachedFile {
    /// Its name, made safe to save ([`safe_file_name`]): `/UF`, else `/F`.
    pub name: String,
    /// Its size in bytes, as the file says (`/Params /Size`), or as it is stored when stored
    /// as it is; `None` when unknown.
    pub size: Option<u64>,
    /// The file specification's own description (`/Desc`); empty when none.
    pub description: String,
    /// Whether the document holds the file (`/EF`). One it only names is a file elsewhere,
    /// which LimarePDF never opens.
    pub embedded: bool,
}

/// `name` made safe to save a file under, on any system: its last part when it is a path,
/// without control characters, the characters Windows refuses turned to `_`, the dots and
/// spaces Windows drops from its end taken off, a name Windows keeps for a device given a
/// `_` before it, and no longer than 200 bytes, its extension kept. "attachment" when
/// nothing is left.
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let kept: String = (last.chars())
        .filter(|c| !c.is_control())
        .map(|c| if REFUSED.contains(&c) { '_' } else { c })
        .collect();
    let kept = kept.trim_start().trim_end_matches(['.', ' ']);
    if kept.is_empty() {
        return "attachment".into();
    }
    let kept = shortened(kept);
    let stem = kept.split('.').next().unwrap_or_default().trim_end();
    match DEVICES.iter().any(|d| d.eq_ignore_ascii_case(stem)) {
        true => format!("_{kept}"),
        false => kept,
    }
}

/// `name` cut to [`MAX_NAME`] bytes, between characters, keeping a short extension.
fn shortened(name: &str) -> String {
    if name.len() <= MAX_NAME {
        return name.to_string();
    }
    let ext = (name.rfind('.'))
        .map(|i| &name[i..])
        .filter(|e| e.len() <= MAX_EXTENSION)
        .unwrap_or_default();
    let mut end = MAX_NAME - ext.len();
    while !name.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &name[..end])
}

impl Pdf {
    /// The file `fs`, a file specification, names: a string naming a file elsewhere, or a
    /// dictionary, its text read within `work`. `None` when it is neither.
    pub(crate) fn file_spec(
        &self,
        fs: &Object,
        work: &mut Work,
    ) -> std::result::Result<Option<AttachedFile>, TooComplex> {
        let Ok((_, fs)) = self.doc.dereference(fs) else {
            return Ok(None);
        };
        let text = |o: Option<&Object>, work: &mut Work| {
            let t = self.text_charged(o, false, work)?;
            Ok::<_, TooComplex>(t.unwrap_or_default())
        };
        let d = match fs {
            Object::String(..) => {
                let name = text(Some(fs), work)?;
                return Ok(Some(AttachedFile {
                    name: safe_file_name(&name),
                    size: None,
                    description: String::new(),
                    embedded: false,
                }));
            }
            Object::Dictionary(d) => d,
            _ => return Ok(None),
        };
        let mut name = String::new();
        for key in [&b"UF"[..], b"F", b"Unix", b"Mac", b"DOS"] {
            name = text(d.get(key).ok(), work)?;
            if !name.trim().is_empty() {
                break;
            }
        }
        let description = text(d.get(b"Desc").ok(), work)?;
        let file = self.embedded_file(d);
        let size = file.and_then(|s| {
            let params = s.dict.get(b"Params").ok().and_then(|o| self.dict_of(o));
            let said = (params.and_then(|p| p.get(b"Size").ok())).and_then(|o| self.int_value(o));
            match said {
                Some(n) => u64::try_from(n).ok(),
                None => s.filters().is_err().then_some(s.content.len() as u64),
            }
        });
        Ok(Some(AttachedFile {
            name: safe_file_name(&name),
            size,
            description,
            embedded: file.is_some(),
        }))
    }

    /// The file file specification `spec` embeds: `/EF`'s `/UF`, else its `/F`.
    fn embedded_file<'a>(&'a self, spec: &'a Dictionary) -> Option<&'a Stream> {
        let ef = self.dict_of(spec.get(b"EF").ok()?)?;
        [&b"UF"[..], b"F"].into_iter().find_map(|k| {
            let (_, o) = self.doc.dereference(ef.get(k).ok()?).ok()?;
            o.as_stream().ok()
        })
    }

    /// The file attachment `id` holds: its name, made safe to save, and the file. Refused
    /// when it isn't a file attachment, when the document doesn't hold the file (it only
    /// names a file elsewhere), when it can't be decoded, and when it decodes to more than
    /// [`MAX_ATTACHED`], however small it is stored.
    pub fn attached_file(&self, id: (u32, u16)) -> Result<(String, Vec<u8>)> {
        self.attached_within(id, MAX_ATTACHED)
    }

    /// [`Pdf::attached_file`], refused past `limit` bytes.
    fn attached_within(&self, id: ObjectId, limit: u64) -> Result<(String, Vec<u8>)> {
        let d = (self.doc.get_dictionary(id)).map_err(|_| anyhow!("no such annotation"))?;
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"FileAttachment") {
            bail!("that comment isn't a file attachment");
        }
        let missing = || anyhow!("the attached file isn't in the document: the comment names it");
        let fs = d.get(b"FS").map_err(|_| missing())?;
        let mut work = Work::new("reading the attached file's name", 1 << 20);
        let file = self.file_spec(fs, &mut work)?.ok_or_else(missing)?;
        let spec = self.dict_of(fs);
        let stream = (spec.and_then(|s| self.embedded_file(s))).ok_or_else(missing)?;
        let cap = usize::try_from(limit).unwrap_or(usize::MAX);
        if stream.filters().is_err() && stream.content.len() > cap {
            bail!("the attached file is {TOO_LARGE} opens");
        }
        match stream.decompressed_content_with_limit(cap) {
            Ok(bytes) => Ok((file.name, bytes)),
            Err(lopdf::Error::Decompress(DecompressError::MemoryLimitExceeded { .. })) => {
                bail!("the attached file is {TOO_LARGE} opens")
            }
            Err(e) => bail!("LimarePDF can't read the attached file: {e}"),
        }
    }

    /// Attach `bytes`, a file named `name`, to page `page_index` (zero-based): a file
    /// attachment whose push pin is centred on `at` (displayed-page points, y down), in
    /// `color`, its description the file's name at first. The file is stored compressed
    /// when that makes it smaller, with its size and when it was attached; its name is made
    /// safe ([`safe_file_name`]). A file larger than [`MAX_ATTACHED`] is refused, with
    /// nothing changed. Returns the attachment's id.
    pub fn add_attachment(
        &mut self,
        page_index: usize,
        at: (f32, f32),
        color: [f32; 3],
        name: &str,
        bytes: &[u8],
        author: &str,
    ) -> Result<(u32, u16)> {
        if bytes.len() as u64 > MAX_ATTACHED {
            bail!("the file is {TOO_LARGE} attaches");
        }
        let name = safe_file_name(name);
        let page = self.page_id_at(page_index)?;
        let (to_user, _, _) = self.vis_down(page);
        let s = NOTE_SIZE / 2.0;
        let r = mx::transform_rect(to_user, [at.0 - s, at.1 - s, at.0 + s, at.1 + s]);
        let params = dictionary! {
            "Size" => bytes.len() as i64,
            "ModDate" => Object::string_literal(pdf_now()),
        };
        let dict = dictionary! { "Type" => "EmbeddedFile", "Params" => params };
        let file = stored(dict, bytes)?;
        // `/F` for readers before `/UF`: its name in ASCII.
        let ascii: Vec<u8> = (name.chars())
            .map(|c| if c.is_ascii() { c as u8 } else { b'_' })
            .collect();
        self.atomically(|p| {
            let file = p.doc.add_object(file);
            let spec = dictionary! {
                "Type" => "Filespec",
                "F" => Object::String(ascii, StringFormat::Literal),
                "UF" => Object::String(encode_text(&name), StringFormat::Literal),
                "EF" => dictionary! { "F" => file, "UF" => file },
            };
            let mut d = dictionary! {
                "Subtype" => "FileAttachment",
                "Rect" => nums(&r),
                "C" => nums(&color),
                "Name" => AttachIcon::PushPin.name(),
                "FS" => spec,
                "F" => FLAGS,
            };
            set_text(&mut d, "Contents", &name);
            p.insert_annot(page, d, author)
        })
    }

    /// Show file attachment `id` with `icon`, drawn again.
    pub fn set_attachment_icon(&mut self, id: (u32, u16), icon: AttachIcon) -> Result<()> {
        let d = (self.doc.get_dictionary(id)).map_err(|_| anyhow!("no such annotation"))?;
        if d.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"FileAttachment") {
            bail!("that comment isn't a file attachment");
        }
        self.atomically(|p| {
            let d = p.doc.get_dictionary_mut(id)?;
            d.set("Name", icon.name());
            d.set("M", Object::string_literal(pdf_now()));
            p.redraw_attachment(id)
        })
    }

    /// Draw file attachment `id`'s icon again as it is now, in place of its drawing:
    /// LimarePDF draws an icon only while it has none, keeping another app's artwork, so
    /// that is taken off first. For a change to how it looks; the caller puts the document
    /// back when this fails ([`Pdf::atomically`]).
    pub(crate) fn redraw_attachment(&mut self, id: ObjectId) -> Result<()> {
        self.doc.get_dictionary_mut(id)?.remove(b"AP");
        self.draw_annotations(&[id])?;
        Ok(())
    }
}

/// A stream of `bytes` with `dict`, compressed (Flate) when that makes it smaller.
fn stored(dict: Dictionary, bytes: &[u8]) -> Result<Stream> {
    use flate2::write::ZlibEncoder;
    use std::io::Write;
    let mut z = ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    z.write_all(bytes)?;
    let packed = z.finish()?;
    let mut s = Stream::new(dict, Vec::new());
    match packed.len() < bytes.len() {
        true => {
            s.dict.set("Filter", "FlateDecode");
            s.set_content(packed);
        }
        false => s.set_content(bytes.to_vec()),
    }
    // Saving compresses what it can; this one is as it should be stored.
    s.allows_compression = false;
    Ok(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A file that decodes to more than the limit is refused, however small it is stored,
    /// through each filter: a decompression bomb opens nothing.
    #[test]
    fn a_file_decoding_past_the_limit_is_refused() {
        let zeros = vec![0u8; 1 << 20];
        let mut p = Pdf::new();
        p.insert_blank(0, 300.0, 200.0).unwrap();
        let id = p.add_attachment(0, (50.0, 50.0), [0.0; 3], "zeros.bin", &zeros, "");
        let id = id.unwrap();
        let d = p.doc.get_dictionary(id).unwrap();
        let fs = d.get(b"FS").unwrap().clone();
        let stored = p.embedded_file(fs.as_dict().unwrap()).unwrap();
        assert!(stored.content.len() < 4096, "stored compressed");
        assert_eq!(p.attached_within(id, 1 << 20).unwrap().1, zeros);
        let err = p.attached_within(id, (1 << 20) - 1).unwrap_err();
        let said = "the attached file is larger than 256 MB, more than LimarePDF opens";
        assert_eq!(err.to_string(), said);
        // Stored as it is, it is refused by its size alone.
        let small = p.add_attachment(0, (80.0, 50.0), [0.0; 3], "a.bin", &[1, 2, 3], "");
        let small = small.unwrap();
        assert_eq!(p.attached_within(small, 3).unwrap().1, [1, 2, 3]);
        assert!(p.attached_within(small, 2).is_err());
    }
}
