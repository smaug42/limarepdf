//! Scans made in the tests: a page drawn as a scanner would see it (in grey, tilted a little,
//! with specks), stored as a picture the way scanners store one, alone on a page.

use image::codecs::jpeg::JpegEncoder;
use image::{ExtendedColorType, GrayImage, Luma};
use limarepdf_core::{render, Pdf};
use lopdf::{dictionary, Dictionary, Stream};
use std::io::Write;

/// How a scan's picture is stored.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Flate,
    Jpeg,
    /// Black and white, darker than 128 black: CCITT group 4.
    Ccitt,
    /// Black and white, darker than 128 black: JBIG2, a generic region coded MMR.
    Jbig2,
}

/// Page `page` of `p` (0-based) as hayro draws it at `dpi`, in grey.
pub fn drawn(p: &mut Pdf, page: usize, dpi: f32) -> GrayImage {
    let hp = render::load(p.snapshot().unwrap(), None).unwrap();
    let b = render::Renderer::new(&hp).render(page, dpi / 72.0).unwrap();
    luma(&b)
}

/// A bitmap's grey: its red.
pub fn luma(b: &render::Bitmap) -> GrayImage {
    GrayImage::from_fn(b.width as u32, b.height as u32, |x, y| {
        Luma([b.rgba[(y as usize * b.width + x as usize) * 4]])
    })
}

/// `content` (a page's, user space) turned `deg` degrees anticlockwise about the middle of a
/// `w` x `h` point page, as a scan lies tilted on the glass: positive, its lines run up to the
/// right.
pub fn turned(content: &str, deg: f32, w: f32, h: f32) -> String {
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (w / 2.0, h / 2.0);
    let (e, f) = (cx - c * cx + s * cy, cy - s * cx - c * cy);
    format!("q {c} {s} {} {c} {e} {f} cm\n{content}\nQ\n", -s)
}

/// `img` turned `deg` degrees anticlockwise about its middle, as a page printed and laid on
/// the glass a little crooked: positive, its lines run up to the right. Each pixel is mixed
/// from the four it falls between; white where nothing of the page turns to.
pub fn tilted(img: &GrayImage, deg: f32) -> GrayImage {
    let (w, h) = img.dimensions();
    let (s, c) = deg.to_radians().sin_cos();
    let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
    let (right, bottom) = (w.saturating_sub(1) as f32, h.saturating_sub(1) as f32);
    let at = |x: f32, y: f32| -> f32 {
        if !(0.0..=right).contains(&x) || !(0.0..=bottom).contains(&y) {
            return 255.0;
        }
        let (x0, y0) = (x.floor() as u32, y.floor() as u32);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x, y| img.get_pixel(x, y)[0] as f32;
        let top = p(x0, y0) * (1.0 - fx) + p(x1, y0) * fx;
        let under = p(x0, y1) * (1.0 - fx) + p(x1, y1) * fx;
        top * (1.0 - fy) + under * fy
    };
    GrayImage::from_fn(w, h, |x, y| {
        // Where on the page this pixel shows: turned back, clockwise (y down).
        let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
        let (sx, sy) = (c * dx - s * dy + cx - 0.5, s * dx + c * dy + cy - 0.5);
        Luma([at(sx, sy).round() as u8])
    })
}

/// Point `(x, y)` (y down) of a `w` x `h` page turned as [`tilted`] turns it.
pub fn tilted_point((x, y): (f32, f32), deg: f32, w: f32, h: f32) -> (f32, f32) {
    let (s, c) = deg.to_radians().sin_cos();
    let (dx, dy) = (x - w / 2.0, y - h / 2.0);
    (c * dx + s * dy + w / 2.0, -s * dx + c * dy + h / 2.0)
}

/// `img` with `n` specks of dust, each a black dot one to three pixels across, put where a
/// simple generator seeded by `seed` says: the same each time.
pub fn specked(mut img: GrayImage, n: usize, seed: u64) -> GrayImage {
    let (w, h) = img.dimensions();
    let mut state = seed | 1;
    let mut next = move || {
        // xorshift64
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state
    };
    for _ in 0..n {
        let (x, y) = ((next() % w as u64) as u32, (next() % h as u64) as u32);
        let size = 1 + (next() % 3) as u32;
        for dy in 0..size {
            for dx in 0..size {
                if x + dx < w && y + dy < h {
                    img.put_pixel(x + dx, y + dy, Luma([0]));
                }
            }
        }
    }
    img
}

/// `img` scanned at `dpi`: a page drawing it alone, as a picture of `kind`.
pub fn scan_at(img: &GrayImage, kind: Kind, dpi: f32) -> Pdf {
    let (w, h) = img.dimensions();
    let mut dict = dictionary! {
        "Type" => "XObject", "Subtype" => "Image", "Width" => w as i64, "Height" => h as i64,
        "ColorSpace" => "DeviceGray", "BitsPerComponent" => 8,
    };
    let black = |p: &Luma<u8>| p[0] < 128;
    let data = match kind {
        Kind::Flate => {
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), Default::default());
            z.write_all(img.as_raw()).unwrap();
            dict.set("Filter", "FlateDecode");
            z.finish().unwrap()
        }
        Kind::Jpeg => {
            let mut out = Vec::new();
            JpegEncoder::new_with_quality(&mut out, 75)
                .encode(img.as_raw(), w, h, ExtendedColorType::L8)
                .unwrap();
            dict.set("Filter", "DCTDecode");
            out
        }
        Kind::Ccitt => {
            dict.set("BitsPerComponent", 1);
            dict.set("Filter", "CCITTFaxDecode");
            let parms = dictionary! { "K" => -1, "Columns" => w as i64, "Rows" => h as i64 };
            dict.set("DecodeParms", parms);
            mmr(img, black)
        }
        Kind::Jbig2 => {
            dict.set("BitsPerComponent", 1);
            dict.set("Filter", "JBIG2Decode");
            jbig2(w, h, &mmr(img, black))
        }
    };
    picture_page(w, h, dpi, Stream::new(dict, data))
}

/// A page drawing `picture`, `w` x `h` pixels, alone at `dpi`, named Im1 in its resources.
pub fn picture_page(w: u32, h: u32, dpi: f32, picture: Stream) -> Pdf {
    let (pw, ph) = (w as f32 * 72.0 / dpi, h as f32 * 72.0 / dpi);
    let mut p = Pdf::new();
    p.insert_blank(0, pw, ph).unwrap();
    let pic = p.doc.add_object(picture);
    let content = format!("q {pw} 0 0 {ph} 0 0 cm /Im1 Do Q");
    let cs = (p.doc).add_object(Stream::new(Dictionary::new(), content.into_bytes()));
    let page = p.page_ids()[0];
    let d = p.doc.get_dictionary_mut(page).unwrap();
    d.set("Contents", cs);
    d.set(
        "Resources",
        dictionary! { "XObject" => dictionary! { "Im1" => pic } },
    );
    p
}

/// `img` coded MMR (CCITT group 4), black where `black` says.
pub fn mmr(img: &GrayImage, black: impl Fn(&Luma<u8>) -> bool) -> Vec<u8> {
    let mut enc = fax::encoder::Encoder::new(fax::VecWriter::new());
    for y in 0..img.height() {
        let pels = (0..img.width()).map(|x| match black(img.get_pixel(x, y)) {
            true => fax::Color::Black,
            false => fax::Color::White,
        });
        enc.encode_line(pels, img.width()).unwrap();
    }
    enc.finish().unwrap().finish()
}

/// A JBIG2 page as PDF holds one, with no file header: its page information and one
/// immediate generic region, `w` x `h`, of `mmr`.
pub fn jbig2(w: u32, h: u32, mmr: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    // Page information: size, no resolution, flags, not striped.
    let mut info = [w.to_be_bytes(), h.to_be_bytes(), [0; 4], [0; 4]].concat();
    info.extend([0, 0, 0]);
    segment(&mut out, 0, 48, &info);
    // The region: size, at 0,0, drawn over the page with OR; coded MMR.
    let mut region = [w.to_be_bytes(), h.to_be_bytes(), [0; 4], [0; 4]].concat();
    region.extend([0, 1]);
    region.extend(mmr);
    segment(&mut out, 1, 38, &region);
    out
}

/// A JBIG2 segment, number `n`, of type `kind`, on page 1, referring to none.
fn segment(out: &mut Vec<u8>, n: u32, kind: u8, data: &[u8]) {
    out.extend(n.to_be_bytes());
    out.extend([kind, 0, 1]);
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(data);
}
