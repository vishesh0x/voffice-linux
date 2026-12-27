//! Pages one under the other on the desk, and the pictures of their parts.

use gtk::prelude::*;
use gtk::{gdk, glib, graphene};
use std::collections::HashMap;

pub const GAP: f64 = 24.0;
pub const PAD: f64 = 32.0;

/// Where each page is. Pages are in points; `zoom` is screen pixels for each point.
#[derive(Default, Clone)]
pub struct Strip {
    pub sizes: Vec<(f64, f64)>,
    pub zoom: f64,
    tops: Vec<f64>,
    pub width: f64,
    pub height: f64,
}

impl Strip {
    pub fn new(sizes: Vec<(f64, f64)>, zoom: f64) -> Strip {
        let mut tops = Vec::with_capacity(sizes.len());
        let (mut y, mut width) = (PAD, 0f64);
        for (w, h) in &sizes {
            tops.push(y);
            y += (h * zoom).round() + GAP;
            width = width.max((w * zoom).round());
        }
        let height = y - GAP + PAD;
        Strip { sizes, zoom, tops, width: width + 2.0 * PAD, height }
    }

    pub fn len(&self) -> usize {
        self.sizes.len()
    }

    /// The box of a page in the content, when the content is `view` wide.
    pub fn rect(&self, i: usize, view: f64) -> (f64, f64, f64, f64) {
        let (w, h) = self.sizes[i];
        let (w, h) = ((w * self.zoom).round(), (h * self.zoom).round());
        (((self.width.max(view) - w) / 2.0).round(), self.tops[i], w, h)
    }

    /// The pages between two heights.
    pub fn visible(&self, y0: f64, y1: f64) -> std::ops::Range<usize> {
        let a = self.tops.partition_point(|t| *t <= y0).saturating_sub(1);
        let b = self.tops.partition_point(|t| *t < y1);
        a..b.max(a)
    }

    /// The page nearest to a point of the content, and the point on it in points.
    pub fn at(&self, x: f64, y: f64, view: f64) -> Option<(usize, f64, f64)> {
        if self.sizes.is_empty() {
            return None;
        }
        // The middle of a gap divides two pages.
        let i = self.tops.partition_point(|t| *t - GAP / 2.0 <= y).saturating_sub(1);
        let (px, py, _, _) = self.rect(i, view);
        Some((i, (x - px) / self.zoom, (y - py) / self.zoom))
    }

    /// The page that takes most of the window. At the start and at the end of a file that scrolls it is the first and the
    /// last page, also when those pages are small.
    pub fn current(&self, y0: f64, h: f64) -> usize {
        if y0 <= 0.0 {
            return 0;
        }
        if y0 + h >= self.height {
            return self.tops.len().saturating_sub(1);
        }
        let show = |i: usize| (self.tops[i] + self.sizes[i].1 * self.zoom).min(y0 + h) - self.tops[i].max(y0);
        self.visible(y0, y0 + h).max_by(|a, b| show(*a).total_cmp(&show(*b)).then(b.cmp(a))).unwrap_or(0)
    }
}

const TILE: i32 = 1024;
const MAX_BYTES: usize = 192 << 20;

/// Pictures of parts of pages, so that scrolling only moves pictures.
#[derive(Default)]
pub struct Tiles {
    map: HashMap<(u64, u32, i32, i32), (gdk::Texture, u64)>,
    bytes: usize,
    clock: u64,
}

pub fn texture(mut s: gtk::cairo::ImageSurface) -> Option<gdk::Texture> {
    let (w, h, stride) = (s.width(), s.height(), s.stride());
    s.flush();
    let data = s.data().ok()?.to_vec();
    Some(gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &glib::Bytes::from_owned(data), stride as usize).upcast())
}

impl Tiles {
    fn trim(&mut self) {
        if self.bytes <= MAX_BYTES {
            return;
        }
        let mut ages: Vec<u64> = self.map.values().map(|v| v.1).collect();
        ages.sort_unstable();
        let cut = ages[ages.len() / 2];
        let bytes = &mut self.bytes;
        self.map.retain(|_, (t, used)| {
            let keep = *used > cut;
            if !keep {
                *bytes -= t.width() as usize * t.height() as usize * 4;
            }
            keep
        });
    }

    /// Shows a page. `key` names its content, `rect` is its place in the window, `k` is screen pixels for each unit of
    /// `draw`, `scale` the display's own scale, and `view` the size of the window.
    #[allow(clippy::too_many_arguments)]
    pub fn paint(&mut self, snap: &gtk::Snapshot, key: u64, rect: (f64, f64, f64, f64), k: f64, scale: f64, view: (f64, f64), draw: &dyn Fn(&gtk::cairo::Context)) {
        self.clock += 1;
        let (x, y, w, h) = rect;
        let (pw, ph) = ((w * scale).ceil() as i32, (h * scale).ceil() as i32);
        let step = f64::from(TILE) / scale;
        let range = |from: f64, size: f64, n: i32| {
            let last = (n - 1) / TILE;
            (((-from) / step).floor().max(0.0) as i32, (((size - from) / step).floor() as i32).min(last))
        };
        let (c0, c1) = range(x, view.0, pw);
        let (r0, r1) = range(y, view.1, ph);
        for r in r0..=r1 {
            for c in c0..=c1 {
                let id = (key, (k * scale * 4096.0) as u32, c, r);
                let clock = self.clock;
                if let Some(t) = self.map.get_mut(&id) {
                    t.1 = clock;
                } else {
                    let (tw, th) = ((pw - c * TILE).min(TILE), (ph - r * TILE).min(TILE));
                    let Ok(s) = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, tw, th) else { continue };
                    if let Ok(cr) = gtk::cairo::Context::new(&s) {
                        cr.translate(-f64::from(c * TILE), -f64::from(r * TILE));
                        cr.scale(k * scale, k * scale);
                        draw(&cr);
                    }
                    let Some(t) = texture(s) else { continue };
                    self.bytes += tw as usize * th as usize * 4;
                    self.map.insert(id, (t, clock));
                }
                let t = &self.map[&id].0;
                let b = graphene::Rect::new(
                    (x + f64::from(c) * step) as f32,
                    (y + f64::from(r) * step) as f32,
                    (f64::from(t.width()) / scale) as f32,
                    (f64::from(t.height()) / scale) as f32,
                );
                snap.append_texture(t, &b);
            }
        }
        self.trim();
    }
}

/// The zoom that a user can pick, in percent of the real size.
pub const ZOOMS: [f64; 12] = [25.0, 33.0, 50.0, 67.0, 75.0, 100.0, 125.0, 150.0, 200.0, 300.0, 400.0, 500.0];

/// Screen pixels for each point at 100 %.
pub const PX: f64 = 96.0 / 72.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Zoom {
    In,
    Out,
    /// The width of the page fills the window.
    Width,
    /// The whole page fits.
    Page,
    Percent(f64),
}

/// The next step up or down from a zoom in percent.
pub fn step(now: f64, up: bool) -> f64 {
    if up {
        ZOOMS.iter().copied().find(|z| *z > now + 0.5).unwrap_or(500.0)
    } else {
        ZOOMS.iter().rev().copied().find(|z| *z < now - 0.5).unwrap_or(25.0)
    }
}

/// The usual page: the one in the middle when all are in a row by their width. One wide page does not make all others small.
pub fn usual(sizes: &[(f64, f64)]) -> (f64, f64) {
    let mut l = sizes.to_vec();
    l.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    l.get(l.len() / 2).map_or((1.0, 1.0), |s| (s.0.max(1.0), s.1.max(1.0)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wide_page_does_not_count() {
        assert_eq!(usual(&[(612.0, 792.0), (842.0, 595.0), (612.0, 792.0)]), (612.0, 792.0));
        assert_eq!(usual(&[]), (1.0, 1.0));
    }

    #[test]
    fn pages_have_places_and_places_have_pages() {
        let s = Strip::new(vec![(100.0, 200.0), (300.0, 100.0), (100.0, 100.0)], 2.0);
        assert_eq!((s.width, s.height), (664.0, 32.0 + 400.0 + 24.0 + 200.0 + 24.0 + 200.0 + 32.0));
        assert_eq!(s.rect(0, 1000.0), (400.0, 32.0, 200.0, 400.0));
        assert_eq!(s.at(410.0, 42.0, 1000.0), Some((0, 5.0, 5.0)));
        assert_eq!(s.at(200.0, 456.0, 1000.0), Some((1, 0.0, 0.0)));
        assert_eq!(s.visible(0.0, 100.0), 0..1);
        assert_eq!(s.visible(440.0, 700.0), 0..3);
        assert_eq!(s.current(440.0, 300.0), 1);
        assert_eq!((s.current(0.0, 900.0), s.current(32.0, 700.0), s.current(312.0, 600.0)), (0, 0, 2));
        assert_eq!((step(100.0, true), step(100.0, false), step(110.0, false), step(500.0, true)), (125.0, 75.0, 100.0, 500.0));
    }
}
