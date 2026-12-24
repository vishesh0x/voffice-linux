//! PDF pages as pictures, made by hayro on a thread of their own.

use gtk::{gdk, glib};
use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::Pdf;
use hayro::kurbo::Affine;
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::vello_cpu::{Pixmap, RasterizerSettings, RenderContext, Resources, TargetInit};
use hayro::{render_into, RenderCache, RenderSettings};
use hayro::hayro_interpret::util::TransformExt;
use std::sync::mpsc;
use std::sync::Arc;

/// A part of a page: the page, screen pixels for each point, and the box in pixels.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Part {
    pub page: usize,
    /// Pixels for each point, times 1024.
    pub scale: u32,
    pub x: i32,
    pub y: i32,
    pub w: u16,
    pub h: u16,
}

fn draw<'a>(pdf: &'a Pdf, cache: &RenderCache<'a>, set: &InterpreterSettings, p: Part) -> Option<Pixmap> {
    let pages = pdf.pages();
    let page = pages.get(p.page)?;
    let mut ctx = RenderContext::new(p.w, p.h);
    let k = f64::from(p.scale) / 1024.0;
    let t = Affine::translate((-f64::from(p.x), -f64::from(p.y))) * Affine::scale(k) * page.initial_transform(true).to_kurbo();
    render_into(page, cache, set, &RenderSettings::default(), &mut ctx, t);
    ctx.flush();
    let mut out = Pixmap::new(p.w, p.h);
    ctx.render_with(&mut out, &mut Resources::default(), RasterizerSettings { target_init: TargetInit::Clear(WHITE), ..Default::default() });
    Some(out)
}

/// The sizes of the pages in points, as they are shown (turned pages are turned).
pub fn sizes(bytes: &Arc<Vec<u8>>) -> Vec<(f64, f64)> {
    let Ok(pdf) = Pdf::new(bytes.clone()) else { return Vec::new() };
    pdf.pages().iter().map(|p| p.render_dimensions()).map(|(w, h)| (f64::from(w).clamp(1.0, 14_400.0), f64::from(h).clamp(1.0, 14_400.0))).collect()
}

/// The first page, small, for the lists of files, as Cairo pixels.
pub fn thumb(bytes: Vec<u8>, width: f64) -> Option<(Vec<u8>, i32, i32, i32)> {
    let pdf = Pdf::new(Arc::new(bytes)).ok()?;
    let (w, h) = pdf.pages().first()?.render_dimensions();
    let k = width / f64::from(w);
    let part = Part { page: 0, scale: (k * 1024.0) as u32, x: 0, y: 0, w: width as u16, h: (f64::from(h) * k).clamp(1.0, width * 2.0) as u16 };
    let m = draw(&pdf, &RenderCache::new(), &InterpreterSettings::default(), part)?;
    let mut d = m.data_as_u8_slice().to_vec();
    d.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    Some((d, i32::from(part.w), i32::from(part.h), i32::from(part.w) * 4))
}

pub enum Ask {
    /// Draw this part of the file with this number.
    Part(u64, Part),
    File(u64, Arc<Vec<u8>>),
}

/// The drawing thread of one window. It ends when the window drops this.
pub struct Worker {
    send: mpsc::Sender<Ask>,
}

impl Worker {
    /// `done(file, part, picture)` runs on the main thread.
    pub fn new(done: impl Fn(u64, Part, gdk::Texture) + 'static) -> Worker {
        let (send, get) = mpsc::channel::<Ask>();
        let (out, back) = async_channel::unbounded::<(u64, Part, gdk::Texture)>();
        std::thread::spawn(move || work(&get, &out));
        glib::spawn_future_local(async move {
            while let Ok((f, p, t)) = back.recv().await {
                done(f, p, t);
            }
        });
        Worker { send }
    }

    pub fn ask(&self, a: Ask) {
        let _ = self.send.send(a);
    }
}

fn work(get: &mpsc::Receiver<Ask>, out: &async_channel::Sender<(u64, Part, gdk::Texture)>) {
    let set = InterpreterSettings::default();
    let mut next: Option<(u64, Arc<Vec<u8>>)> = None;
    // Requests for a file that has not come yet.
    let mut early: Vec<Ask> = Vec::new();
    loop {
        let (id, bytes) = match next.take() {
            Some(f) => f,
            None => match get.recv() {
                Ok(Ask::File(id, b)) => (id, b),
                Ok(Ask::Part(..)) => continue,
                Err(_) => return,
            },
        };
        let Ok(pdf) = Pdf::new(bytes) else { continue };
        let cache = RenderCache::new();
        let mut asks = std::mem::take(&mut early);
        while next.is_none() {
            // The newest request first: it is what the user looks at now.
            if asks.is_empty() {
                let Ok(first) = get.recv() else { return };
                asks.push(first);
            }
            asks.extend(get.try_iter());
            while let Some(a) = asks.pop() {
                match a {
                    Ask::File(new, b) => {
                        early.retain(|a| matches!(a, Ask::Part(f, _) if *f == new));
                        next = Some((new, b));
                        break;
                    }
                    Ask::Part(f, p) if f == id => {
                        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| draw(&pdf, &cache, &set, p))).ok().flatten();
                        let t = match made {
                            Some(m) => texture(&m, p),
                            // A page that cannot be drawn shows as an empty page.
                            None => texture(&Pixmap::new(p.w, p.h), p),
                        };
                        if out.send_blocking((id, p, t)).is_err() {
                            return;
                        }
                        asks.extend(get.try_iter());
                    }
                    Ask::Part(f, _) if f > id => early.push(a),
                    Ask::Part(..) => {}
                }
            }
        }
    }
}

fn texture(m: &Pixmap, p: Part) -> gdk::Texture {
    use gtk::prelude::*;
    let b = glib::Bytes::from(m.data_as_u8_slice());
    gdk::MemoryTexture::new(i32::from(p.w), i32::from(p.h), gdk::MemoryFormat::R8g8b8a8Premultiplied, &b, usize::from(p.w) * 4).upcast()
}

/// A whole page for the printer, at 300 dots per inch when that fits in memory.
pub fn print(bytes: &Arc<Vec<u8>>, page: usize, (w, h): (f64, f64)) -> Option<gtk::cairo::ImageSurface> {
    let k = (300.0f64 / 72.0).min(7000.0 / w.max(h));
    picture(bytes, page, (w, h), k)
}

/// A whole page as Cairo pixels, `k` pixels for each point.
pub fn picture(bytes: &Arc<Vec<u8>>, page: usize, (w, h): (f64, f64), k: f64) -> Option<gtk::cairo::ImageSurface> {
    let pdf = Pdf::new(bytes.clone()).ok()?;
    let part = Part { page, scale: (k * 1024.0) as u32, x: 0, y: 0, w: (w * k).ceil() as u16, h: (h * k).ceil() as u16 };
    let m = draw(&pdf, &RenderCache::new(), &InterpreterSettings::default(), part)?;
    let mut d = m.data_as_u8_slice().to_vec();
    d.as_chunks_mut::<4>().0.iter_mut().for_each(|p| p.swap(0, 2));
    gtk::cairo::ImageSurface::create_for_data(d, gtk::cairo::Format::ARgb32, i32::from(part.w), i32::from(part.h), i32::from(part.w) * 4).ok()
}
