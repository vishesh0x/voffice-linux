//! Pictures in files, decoded to Cairo surfaces. A decoded picture is kept for a while, because a page is drawn many times.

use cairo::{Context, Format, ImageSurface};
use std::cell::RefCell;
use std::hash::{Hash, Hasher};
use std::io::Cursor;
use std::rc::Rc;

/// The memory that decoded pictures of one thread may use.
const CACHE_BYTES: usize = 256 << 20;
/// A longer side than this is scaled down: no screen or printer shows more.
const MAX_SIDE: u32 = 4096;

type Slot = (u64, Option<Rc<ImageSurface>>, usize);

thread_local! {
    static CACHE: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

/// A key for the bytes of a picture: its length and parts of its data (a whole hash of a large photo at each drawing is slow).
pub fn key(bytes: &[u8]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.len().hash(&mut h);
    let step = (bytes.len() / 64).max(1);
    bytes.iter().step_by(step).for_each(|b| b.hash(&mut h));
    bytes[..bytes.len().min(256)].hash(&mut h);
    bytes[bytes.len().saturating_sub(256)..].hash(&mut h);
    h.finish()
}

/// The picture as premultiplied ARGB pixels, or None when it cannot be read.
pub fn decode(bytes: &[u8]) -> Option<image::RgbaImage> {
    let mut r = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(40_000);
    limits.max_image_height = Some(40_000);
    limits.max_alloc = Some(1 << 30);
    r.limits(limits);
    let mut dec = r.into_decoder().ok()?;
    let turn = image::ImageDecoder::orientation(&mut dec).unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec).ok()?;
    img.apply_orientation(turn);
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle);
    }
    Some(img.into_rgba8())
}

/// Whether a JPEG has the four colours of a printer.
fn four_inks(b: &[u8]) -> bool {
    let mut q = 2;
    while let Some([0xFF, kind, hi, lo]) = b.get(q..q + 4) {
        if matches!(kind, 0xC0..=0xCF) && !matches!(kind, 0xC4 | 0xC8 | 0xCC) {
            return b.get(q + 9) == Some(&4);
        }
        q += 2 + usize::from(u16::from_be_bytes([*hi, *lo]));
    }
    false
}

pub fn surface(img: &image::RgbaImage) -> Option<ImageSurface> {
    let (w, h) = img.dimensions();
    let mut s = ImageSurface::create(Format::ARgb32, w as i32, h as i32).ok()?;
    let stride = s.stride() as usize;
    {
        let mut d = s.data().ok()?;
        for (y, row) in img.rows().enumerate() {
            for (x, p) in row.enumerate() {
                let [r, g, b, a] = p.0;
                let m = |v: u8| (u32::from(v) * u32::from(a) + 127) / 255;
                let v = (u32::from(a) << 24) | (m(r) << 16) | (m(g) << 8) | m(b);
                let at = y * stride + x * 4;
                d[at..at + 4].copy_from_slice(&v.to_ne_bytes());
            }
        }
    }
    s.mark_dirty();
    Some(s)
}

/// The decoded picture, from the cache when it is there.
pub fn get(bytes: &[u8]) -> Option<Rc<ImageSurface>> {
    let k = key(bytes);
    let hit = CACHE.with(|c| {
        let mut c = c.borrow_mut();
        let i = c.iter().position(|(q, _, _)| *q == k)?;
        let hit = c.remove(i);
        let s = hit.1.clone();
        c.push(hit);
        Some(s)
    });
    if let Some(s) = hit {
        return s;
    }
    let s = if documents_core::metafile::is_metafile(bytes) || bytes.starts_with(&[0x1F, 0x8B]) { crate::meta::surface(bytes) } else {
        // A PNG with a wrong check sum still has its picture.
        use documents_core::doc::picture;
        decode(bytes).or_else(|| decode(&picture::mended_png(bytes)?)).or_else(|| decode(&picture::rest_of_png(bytes)?)).and_then(|i| surface(&i))
    }
    .map(Rc::new);
    let size = s.as_ref().map_or(0, |s| s.stride() as usize * s.height() as usize);
    if let Some(s) = &s {
        // A JPEG goes into a PDF as it is, so an exported file stays small and sharp.
        let plain = bytes.starts_with(&[0xFF, 0xD8]) && documents_core::doc::picture::size_of(bytes) == Some((s.width(), s.height()))
            // Cairo would write the four inks of a print picture the other way round.
            && !four_inks(bytes);
        if plain {
            // Cairo keeps the bytes, so they must be a copy.
            #[allow(clippy::unnecessary_to_owned)]
            let _ = s.set_mime_data("image/jpeg", bytes.to_vec());
        }
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        c.push((k, s.clone(), size));
        while c.len() > 1 && c.iter().map(|e| e.2).sum::<usize>() > CACHE_BYTES {
            c.remove(0);
        }
    });
    s
}

/// The picture with its colours changed as a slide says.
pub fn changed(bytes: &[u8], how: &[documents_core::slides::model::Recolor]) -> Option<Rc<ImageSurface>> {
    if how.is_empty() {
        return get(bytes);
    }
    // Kept under a key of its own, because the change goes over each pixel.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (key(bytes), format!("{how:?}")).hash(&mut h);
    let k = h.finish();
    let hit = CACHE.with(|c| c.borrow().iter().find(|e| e.0 == k).map(|e| e.1.clone()));
    if let Some(s) = hit {
        return s;
    }
    let from = get(bytes)?;
    let (w, h) = (from.width(), from.height());
    let mut s = ImageSurface::create(Format::ARgb32, w, h).ok()?;
    {
        let cr = Context::new(&s).ok()?;
        cr.set_source_surface(&*from, 0.0, 0.0).ok()?;
        cr.paint().ok()?;
    }
    {
        let mut d = s.data().ok()?;
        let mut last = ([0u8; 4], [0u8; 4]);
        for p in d.as_chunks_mut::<4>().0 {
            let v = *p;
            // Neighbours often have the same colour.
            if v != last.0 {
                let n = u32::from_ne_bytes(v);
                let a = n >> 24;
                let part = |s: u32| (((n >> s) & 255) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
                let q = how.iter().fold([part(16), part(8), part(0), a as u8], |p, r| r.on(p));
                let m = |v: u8| (u32::from(v) * u32::from(q[3]) + 127) / 255;
                last = (v, ((u32::from(q[3]) << 24) | (m(q[0]) << 16) | (m(q[1]) << 8) | m(q[2])).to_ne_bytes());
            }
            *p = last.1;
        }
    }
    s.mark_dirty();
    let size = s.stride() as usize * h as usize;
    let s = Rc::new(s);
    CACHE.with(|c| c.borrow_mut().push((k, Some(s.clone()), size)));
    Some(s)
}

/// Which part of a picture shows, as fractions to cut from each side. A negative cut leaves a gap on that side.
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Crop {
    pub l: f64,
    pub t: f64,
    pub r: f64,
    pub b: f64,
}

/// Draws the picture so that its visible part fills the box. The caller sets a clip for shapes.
pub fn draw(cr: &Context, s: &ImageSurface, x: f64, y: f64, w: f64, h: f64, crop: Crop, opacity: f64) {
    let (fw, fh) = (1.0 - crop.l - crop.r, 1.0 - crop.t - crop.b);
    if fw <= 0.001 || fh <= 0.001 || w <= 0.0 || h <= 0.0 || s.width() == 0 || s.height() == 0 {
        return;
    }
    let _ = cr.save();
    cr.rectangle(x, y, w, h);
    cr.clip();
    let (sx, sy) = (w / fw / f64::from(s.width()), h / fh / f64::from(s.height()));
    cr.translate(x - crop.l * w / fw, y - crop.t * h / fh);
    cr.scale(sx, sy);
    let _ = cr.set_source_surface(s, 0.0, 0.0);
    let p = cr.source();
    p.set_filter(cairo::Filter::Good);
    if opacity >= 0.999 {
        let _ = cr.paint();
    } else {
        let _ = cr.paint_with_alpha(opacity.clamp(0.0, 1.0));
    }
    let _ = cr.restore();
}
