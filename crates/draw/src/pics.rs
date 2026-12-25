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
    let s = if documents_core::metafile::is_metafile(bytes) || bytes.starts_with(&[0x1F, 0x8B]) { crate::meta::surface(bytes) } else { decode(bytes).and_then(|i| surface(&i)) }.map(Rc::new);
    let size = s.as_ref().map_or(0, |s| s.stride() as usize * s.height() as usize);
    if let Some(s) = &s {
        // A JPEG goes into a PDF as it is, so an exported file stays small and sharp.
        let plain = bytes.starts_with(&[0xFF, 0xD8]) && documents_core::doc::picture::size_of(bytes) == Some((s.width(), s.height()));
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
