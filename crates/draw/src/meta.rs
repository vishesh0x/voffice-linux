//! Draws the EMF and WMF pictures of Windows programs, which the core turns into lines, areas and text.

use crate::fonts;
use crate::ink::{rgba, Ink};
use crate::pics;
use cairo::{Context, Format, ImageSurface};
use documents_core::metafile::{self, Fill, Line, Op, Played, Words};
use documents_core::slides::geom::PathCmd;

/// The longest side of the picture in pixels, and its pixels for each point.
const LONGEST: f64 = 3000.0;
const FINE: f64 = 4.0;

/// Tells the core that this app draws metafiles. Call it once, before a file is read.
pub fn init() {
    metafile::set_painter(|b| {
        let mut s = surface(b)?;
        let (w, h, stride) = (s.width() as u32, s.height() as u32, s.stride() as usize);
        let data = s.data().ok()?;
        let im = image::RgbaImage::from_fn(w, h, |x, y| {
            let at = y as usize * stride + x as usize * 4;
            let v = u32::from_ne_bytes([data[at], data[at + 1], data[at + 2], data[at + 3]]);
            let a = v >> 24;
            let c = |k: u32| ((v >> k & 0xFF) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            image::Rgba([c(16), c(8), c(0), a as u8])
        });
        let mut out = std::io::Cursor::new(Vec::new());
        im.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(out.into_inner())
    });
}

/// A metafile as pixels.
pub fn surface(b: &[u8]) -> Option<ImageSurface> {
    let p = metafile::play(b)?;
    let (w, h) = (f64::from(p.w), f64::from(p.h));
    // A small picture is often shown larger than it says.
    let k = (LONGEST / w.max(h)).min(FINE).max(600.0 / w.max(h));
    let s = ImageSurface::create(Format::ARgb32, (w * k).ceil().max(1.0) as i32, (h * k).ceil().max(1.0) as i32).ok()?;
    let cr = Context::new(&s).ok()?;
    cr.scale(k, k);
    draw(&cr, &p);
    drop(cr);
    s.flush();
    Some(s)
}

fn trace(cr: &Context, path: &[PathCmd], even_odd: bool) {
    cr.new_path();
    let f = f64::from;
    for c in path {
        match *c {
            PathCmd::Move(x, y) => cr.move_to(f(x), f(y)),
            PathCmd::Line(x, y) => cr.line_to(f(x), f(y)),
            PathCmd::Cubic(a, b, c, d, x, y) => cr.curve_to(f(a), f(b), f(c), f(d), f(x), f(y)),
            PathCmd::Quad(a, b, x, y) => cr.curve_to(f(a), f(b), f(a), f(b), f(x), f(y)),
            PathCmd::Close => cr.close_path(),
        }
    }
    cr.set_fill_rule(if even_odd { cairo::FillRule::EvenOdd } else { cairo::FillRule::Winding });
}

/// Draws the commands in points, with the corner of the picture at (0, 0).
pub fn draw(cr: &Context, p: &Played) {
    let start = || {
        let _ = cr.save();
        cr.rectangle(-1.0, -1.0, f64::from(p.w) + 2.0, f64::from(p.h) + 2.0);
        cr.clip();
    };
    start();
    for op in &p.ops {
        match op {
            Op::Shape { path, even_odd, fill, line } => {
                if let Some(f) = fill {
                    trace(cr, path, *even_odd);
                    area(cr, f);
                }
                if let Some(l) = line {
                    trace(cr, path, *even_odd);
                    stroke(cr, l);
                }
            }
            Op::Bitmap { w, h, rgba, at } => {
                if let Some(s) = image::RgbaImage::from_raw(*w, *h, rgba.clone()).and_then(|i| pics::surface(&i)) {
                    place(cr, &s, at);
                }
            }
            Op::File { bytes, at } => {
                if let Some(s) = pics::get(bytes) {
                    place(cr, &s, at);
                }
            }
            Op::Text(t) => words(cr, t),
            Op::Clip { path, even_odd } => {
                trace(cr, path, *even_odd);
                cr.clip();
            }
            Op::Unclip => {
                let _ = cr.restore();
                start();
            }
        }
    }
    let _ = cr.restore();
}

fn area(cr: &Context, f: &Fill) {
    match f {
        Fill::Solid(c) => {
            cr.color(*c);
            let _ = cr.fill();
        }
        Fill::Linear { from, to, a, b } => {
            let g = cairo::LinearGradient::new(from.0.into(), from.1.into(), to.0.into(), to.1.into());
            for (at, c) in [(0.0, a), (1.0, b)] {
                let (r, gr, b, al) = rgba(*c);
                g.add_color_stop_rgba(at, r, gr, b, al);
            }
            if cr.set_source(&g).is_ok() {
                let _ = cr.fill();
            }
        }
        Fill::Hatch { kind, color, under } => cr.saved(|cr| {
            if let Some(u) = under {
                cr.color(*u);
                let _ = cr.fill_preserve();
            }
            let (x0, y0, x1, y1) = cr.fill_extents().unwrap_or_default();
            cr.clip();
            let step = 6.0f64.max((x1 - x0).max(y1 - y0) / 2000.0);
            let n = ((x1 - x0).max(y1 - y0) / step) as i32 + 2;
            let tall = y1 - y0;
            for i in 0..=n {
                let d = f64::from(i) * step;
                if matches!(kind, 0 | 4) {
                    cr.segment(x0, y0 + d, x1, y0 + d, 0.6, *color);
                }
                if matches!(kind, 1 | 4) {
                    cr.segment(x0 + d, y0, x0 + d, y1, 0.6, *color);
                }
            }
            let long = ((x1 - x0 + tall) / step) as i32 + 1;
            for i in 0..=long {
                let d = f64::from(i) * step;
                if matches!(kind, 2 | 5) {
                    cr.segment(x0 + d - tall, y0, x0 + d, y1, 0.6, *color);
                }
                if matches!(kind, 3 | 5) {
                    cr.segment(x0 + d, y0, x0 + d - tall, y1, 0.6, *color);
                }
            }
        }),
    }
}

fn stroke(cr: &Context, l: &Line) {
    cr.saved(|cr| {
        cr.color(l.color);
        cr.set_line_width(l.width.into());
        cr.set_dash(&l.dash.iter().map(|d| f64::from(*d)).collect::<Vec<_>>(), 0.0);
        if l.round {
            cr.set_line_cap(cairo::LineCap::Round);
            cr.set_line_join(cairo::LineJoin::Round);
        }
        let _ = cr.stroke();
    });
}

fn place(cr: &Context, s: &ImageSurface, at: &[f32; 6]) {
    let [x, y, ax, ay, bx, by] = at.map(f64::from);
    let (w, h) = (f64::from(s.width()), f64::from(s.height()));
    cr.saved(|cr| {
        cr.transform(cairo::Matrix::new(ax / w, ay / w, bx / h, by / h, x, y));
        if cr.set_source_surface(s, 0.0, 0.0).is_ok() {
            cr.source().set_filter(cairo::Filter::Good);
            cr.source().set_extend(cairo::Extend::Pad);
            cr.rectangle(0.0, 0.0, w, h);
            let _ = cr.fill();
        }
    });
}

fn words(cr: &Context, t: &Words) {
    let mut d = fonts::desc(Some(&t.font), f64::from(t.size), t.bold, t.italic);
    // The size is that of the em in points, whatever the screen.
    d.set_absolute_size(f64::from(t.size) * f64::from(pango::SCALE));
    let l = fonts::layout(&t.text, &d);
    let (w, h) = fonts::size(&l);
    let base = fonts::pt(l.baseline());
    let k = f64::from(t.stretch);
    let long: f64 = t.steps.iter().map(|s| f64::from(*s)).sum();
    let wide = if long > 0.0 { long } else { w * k };
    let x = match t.align { 1 => -wide / 2.0, 2 => -wide, _ => 0.0 };
    let y = match t.hold { 0 => -base, 2 => -h, _ => 0.0 };
    cr.saved(|cr| {
        cr.translate(t.x.into(), t.y.into());
        cr.rotate(f64::from(t.turn).to_radians());
        cr.color(t.color);
        if long > 0.0 && w > 0.0 {
            // The file says how long the text is; our font can be a little wider or narrower.
            cr.translate(x, y);
            cr.scale((long / w).clamp(0.4, 2.5), 1.0);
        } else {
            cr.translate(x, y);
            cr.scale(k, 1.0);
        }
        cr.move_to(0.0, 0.0);
        pangocairo::functions::show_layout(cr, &l);
        for (on, at) in [(t.underline, base + h * 0.1), (t.strike, base - h * 0.22)] {
            if on {
                cr.segment(0.0, at, w, at, (h * 0.05).max(0.3), t.color);
            }
        }
    });
}
