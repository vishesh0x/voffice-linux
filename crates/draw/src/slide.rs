//! Draws slides: shapes with the core's outlines, their fills, lines and shadows, pictures, tables, charts and text.

use crate::chart;
use documents_core::plot::{Kind, Plot};
use crate::fonts::{self, units};
use crate::ink::{luminance, rgba, Ink};
use crate::{pics, slide_table, slide_text};
use cairo::Context;

use documents_core::slides::geom::{self, PathCmd, SubPath};
use documents_core::slides::model::{Deck, SChart, SShape, STile, SlideM};
use documents_core::slides::paint as rules;
use documents_core::slides::style::{Dash, Fill, Shadow};

const INK: u32 = 0xFF11_1111;

/// Draws a whole slide in a box of `w` x `h` with its corner at (0, 0).
pub fn slide(cr: &Context, deck: &Deck, s: &SlideM, w: f64, h: f64) {
    background(cr, s, w, h);
    for sh in &s.shapes {
        shape(cr, deck, s, sh, w, h);
    }
}

pub fn background(cr: &Context, s: &SlideM, w: f64, h: f64) {
    cr.fill_rect(0.0, 0.0, w, h, 0xFFFF_FFFF);
    if let Some(bg) = s.bg {
        cr.fill_rect(0.0, 0.0, w, h, bg as u32);
    }
}

/// Whether text without its own colour is light on this slide.
fn is_dark(s: &SlideM) -> bool {
    s.bg.is_some_and(|b| luminance(b as u32) < 0.4)
}

fn trace(cr: &Context, p: &SubPath) {
    cr.new_path();
    let f = f64::from;
    for c in &p.cmds {
        match *c {
            PathCmd::Move(x, y) => cr.move_to(f(x), f(y)),
            PathCmd::Line(x, y) => cr.line_to(f(x), f(y)),
            PathCmd::Cubic(a, b, c, d, x, y) => cr.curve_to(f(a), f(b), f(c), f(d), f(x), f(y)),
            PathCmd::Quad(a, b, x, y) => {
                let (x0, y0) = cr.current_point().unwrap_or((f(a), f(b)));
                let (a, b, x, y) = (f(a), f(b), f(x), f(y));
                cr.curve_to(x0 + (a - x0) * 2.0 / 3.0, y0 + (b - y0) * 2.0 / 3.0, x + (a - x) * 2.0 / 3.0, y + (b - y) * 2.0 / 3.0, x, y);
            }
            PathCmd::Close => cr.close_path(),
        }
    }
}

/// DrawingML's darker and lighter sides (a cube, a can).
fn shaded(c: u32, shade: i8) -> u32 {
    match shade {
        s if s < 0 => crate::ink::mix(c, c & 0xFF00_0000, 0.4),
        s if s > 0 => crate::ink::mix(c, c | 0x00FF_FFFF, 0.4),
        _ => c,
    }
}

struct Pen {
    color: u32,
    width: f64,
    dash: Dash,
    head: u8,
    tail: u8,
}

fn pen_of(sh: &SShape, k: f64) -> Option<Pen> {
    if sh.table.is_some() {
        return None;
    }
    let look = sh.look.as_ref().and_then(|l| l.line.as_ref());
    let color = match look {
        Some(l) => l.color?,
        None => sh.line? as u32,
    };
    let w = look.map_or(sh.line_w, |l| l.width_pt);
    let width = if w > 0.0 { f64::from(w) } else { 0.75 } * k;
    let ends = look.map_or((0, 0), |l| (l.head, l.tail));
    let end = |a: i32, b: u8| if a > 0 { a as u8 } else { b };
    Some(Pen { color, width: width.max(0.2), dash: look.map_or(Dash::Solid, |l| l.dash), head: end(sh.head, ends.0), tail: end(sh.tail, ends.1) })
}

/// Sets the fill of a shape as the source of the context. Gives the colour that stands for it, or None without a fill.
fn set_fill(cr: &Context, sh: &SShape, w: f64, h: f64, shade: i8) -> Option<u32> {
    match sh.look.as_ref().and_then(|l| l.fill.as_ref()) {
        Some(f @ (Fill::None | Fill::Solid(_))) => set_paint(cr, f, w, h, shade),
        Some(f @ (Fill::Linear { stops, .. } | Fill::Radial { stops, .. })) if stops.len() > 1 => set_paint(cr, f, w, h, shade),
        _ => set_paint(cr, &Fill::Solid(sh.fill? as u32), w, h, shade),
    }
}

/// Sets a fill for a box of `w` x `h` as the source of the context, and gives the colour that stands for it.
pub(crate) fn set_paint(cr: &Context, fill: &Fill, w: f64, h: f64, shade: i8) -> Option<u32> {
    let stops = |g: &cairo::Gradient, l: &[(f32, u32)]| {
        for (at, c) in l {
            let (r, gr, b, a) = rgba(shaded(*c, shade));
            g.add_color_stop_rgba(f64::from(*at), r, gr, b, a);
        }
    };
    let main = |l: &[(f32, u32)]| l.iter().map(|s| s.1).max_by_key(|c| c >> 24).filter(|c| c >> 24 != 0);
    match fill {
        Fill::Linear { angle_deg, stops: l } if !l.is_empty() => {
            let g = rules::gradient_line(*angle_deg, w as f32, h as f32).map(f64::from);
            let p = cairo::LinearGradient::new(g[0], g[1], g[2], g[3]);
            stops(&p, l);
            let _ = cr.set_source(&p);
            main(l)
        }
        Fill::Radial { stops: l, center } if !l.is_empty() => {
            let (x, y, r) = rules::radial(*center, w as f32, h as f32);
            let p = cairo::RadialGradient::new(f64::from(x), f64::from(y), 0.0, f64::from(x), f64::from(y), f64::from(r));
            stops(&p, l);
            let _ = cr.set_source(&p);
            main(l)
        }
        Fill::Solid(c) => {
            cr.color(shaded(*c, shade));
            (c >> 24 != 0).then_some(*c)
        }
        _ => None,
    }
}

/// Paints a picture that repeats over a box of `w` x `h` points.
fn tiled(cr: &Context, s: &cairo::ImageSurface, t: &STile, w: f64, h: f64, opacity: f64) {
    let (tw, th) = (f64::from(t.w).max(0.5), f64::from(t.h).max(0.5));
    let at = |align: u8, size: f64, tile: f64, d: f32| match align { 1 => (size - tile) / 2.0, 2 => size - tile, _ => 0.0 } + f64::from(d);
    let (x, y) = (at(t.align.0, w, tw, t.dx), at(t.align.1, h, th, t.dy));
    let p = cairo::SurfacePattern::create(s);
    p.set_extend(if t.flip.0 || t.flip.1 { cairo::Extend::Reflect } else { cairo::Extend::Repeat });
    p.set_filter(if s.width() <= 8 { cairo::Filter::Nearest } else { cairo::Filter::Good });
    let mut m = cairo::Matrix::identity();
    m.scale(f64::from(s.width()) / tw, f64::from(s.height()) / th);
    m.translate(-x, -y);
    p.set_matrix(m);
    let _ = cr.set_source(&p);
    cr.rectangle(0.0, 0.0, w, h);
    cr.clip();
    let _ = cr.paint_with_alpha(opacity.clamp(0.0, 1.0));
}

fn set_pen(cr: &Context, p: &Pen) {
    cr.color(p.color);
    cr.set_line_width(p.width);
    let d: Vec<f64> = rules::dash_pattern(p.dash).into_iter().map(|v| f64::from(v) * p.width).collect();
    cr.set_dash(&d, 0.0);
    cr.set_line_join(cairo::LineJoin::Miter);
}

/// The two ends of an open line, each with the point that the line comes from.
#[allow(clippy::type_complexity)]
fn ends_of(paths: &[SubPath]) -> Option<[((f32, f32), (f32, f32)); 2]> {
    let c: Vec<&PathCmd> = paths.iter().find(|p| p.stroke)?.cmds.iter().filter(|c| !matches!(c, PathCmd::Close)).collect();
    let end = |c: &PathCmd| match *c {
        PathCmd::Move(x, y) | PathCmd::Line(x, y) | PathCmd::Cubic(_, _, _, _, x, y) | PathCmd::Quad(_, _, x, y) => (x, y),
        PathCmd::Close => (0.0, 0.0),
    };
    let (a, b, y, z) = (c.first()?, c.get(1)?, c.get(c.len().checked_sub(2)?)?, c.last()?);
    let next = match *b {
        PathCmd::Cubic(x, y, ..) | PathCmd::Quad(x, y, ..) => (*x, *y),
        c => end(c),
    };
    let prev = match *z {
        PathCmd::Cubic(_, _, x, y, _, _) | PathCmd::Quad(x, y, _, _) => (*x, *y),
        _ => end(y),
    };
    Some([(next, end(a)), (prev, end(z))])
}

fn outline(cr: &Context, sh: &SShape, w: f64, h: f64, k: f64, fill: bool, line: bool) {
    let o = geom::outline(&sh.geom, w as f32, h as f32, &sh.adj);
    let pen = pen_of(sh, k).filter(|_| line);
    for p in &o.paths {
        if fill && p.fill && !o.open && set_fill(cr, sh, w, h, p.shade).is_some() {
            trace(cr, p);
            let _ = cr.fill();
        }
        if let (Some(pen), true) = (&pen, p.stroke) {
            set_pen(cr, pen);
            if o.open { trace(cr, &geom::cut_for_heads(p, pen.head, pen.tail, pen.width as f32)) } else { trace(cr, p) }
            let _ = cr.stroke();
        }
    }
    if let (Some(pen), true) = (&pen, o.open) {
        if let Some(ends) = ends_of(&o.paths) {
            for (kind, (from, tip)) in [(pen.head, ends[0]), (pen.tail, ends[1])] {
                if kind > 0 {
                    let a = geom::arrow_head(kind, from, tip, pen.width as f32);
                    cr.color(pen.color);
                    cr.set_dash(&[], 0.0);
                    trace(cr, &a);
                    let _ = if a.fill { cr.fill() } else { cr.stroke() };
                }
            }
        }
    }
    cr.set_dash(&[], 0.0);
}

fn shadow(cr: &Context, sh: &SShape, s: &Shadow, w: f64, h: f64, k: f64) {
    let o = geom::outline(&sh.geom, w as f32, h as f32, &sh.adj);
    let filled = sh.fill.is_some() || sh.image.is_some() || matches!(sh.look.as_ref().and_then(|l| l.fill.as_ref()), Some(Fill::Solid(_) | Fill::Linear { .. } | Fill::Radial { .. }));
    if o.open || !filled {
        return;
    }
    let (dx, dy) = rules::shadow_offset(s);
    let (r, g, b, a) = rgba(s.color);
    // A soft edge from a few outlines of growing width, each faint. It stays a vector drawing in a PDF.
    let blur = f64::from(s.blur_pt) * k;
    let n = if blur > 0.5 { 6 } else { 1 };
    cr.saved(|cr| {
        cr.translate(f64::from(dx) * k, f64::from(dy) * k);
        cr.set_line_join(cairo::LineJoin::Round);
        for i in 0..n {
            let grow = if n == 1 { 0.0 } else { blur * (1.0 - i as f64 / n as f64) };
            cr.set_source_rgba(r, g, b, a / n as f64);
            for p in o.paths.iter().filter(|p| p.fill) {
                trace(cr, p);
                if grow > 0.0 {
                    let _ = cr.fill_preserve();
                    cr.set_line_width(grow);
                    let _ = cr.stroke();
                } else {
                    let _ = cr.fill();
                }
            }
        }
    });
}

/// Draws one shape of a slide that is `w` x `h`.
pub fn shape(cr: &Context, deck: &Deck, s: &SlideM, sh: &SShape, w: f64, h: f64) {
    let k = w / f64::from(deck.w_pt.max(1.0));
    let (x, y) = (f64::from(sh.x) * w, f64::from(sh.y) * h);
    let (bw, bh) = (f64::from(sh.w) * w, f64::from(sh.h) * h);
    if ![x, y, bw, bh].iter().all(|v| v.is_finite() && v.abs() < 1e6) {
        return;
    }
    let dark = is_dark(s);
    cr.saved(|cr| {
        cr.translate(x, y);
        if sh.rotation != 0.0 {
            cr.translate(bw / 2.0, bh / 2.0);
            cr.rotate(f64::from(sh.rotation).to_radians());
            cr.translate(-bw / 2.0, -bh / 2.0);
        }
        let flips = |cr: &Context| {
            if sh.flip_h || sh.flip_v {
                cr.translate(bw / 2.0, bh / 2.0);
                cr.scale(if sh.flip_h { -1.0 } else { 1.0 }, if sh.flip_v { -1.0 } else { 1.0 });
                cr.translate(-bw / 2.0, -bh / 2.0);
            }
        };
        cr.saved(|cr| {
            flips(cr);
            if let Some(sd) = sh.look.as_ref().and_then(|l| l.shadow.as_ref()) {
                shadow(cr, sh, sd, bw, bh, k);
            }
            outline(cr, sh, bw, bh, k, true, sh.image.is_none());
        });
        if let Some(img) = &sh.image {
            cr.saved(|cr| {
                flips(cr);
                let o = geom::outline(&sh.geom, bw as f32, bh as f32, &sh.adj);
                if sh.geom != "rect" && !o.open {
                    // The picture lies in all parts of the shape.
                    let whole = SubPath { cmds: o.paths.iter().filter(|p| p.fill).flat_map(|p| p.cmds.iter().copied()).collect(), fill: true, stroke: false, shade: 0 };
                    if !whole.cmds.is_empty() {
                        trace(cr, &whole);
                        cr.clip();
                    }
                }
                let c = sh.crop.unwrap_or_default();
                let crop = pics::Crop { l: f64::from(c.left), t: f64::from(c.top), r: f64::from(c.right), b: f64::from(c.bottom) };
                match pics::changed(&img.bytes, &sh.recolor) {
                    Some(s) if sh.tile.is_some() => {
                        cr.scale(k, k);
                        sh.tile.iter().for_each(|t| tiled(cr, &s, t, bw / k, bh / k, f64::from(sh.opacity)));
                    }
                    Some(s) => pics::draw(cr, &s, 0.0, 0.0, bw, bh, crop, f64::from(sh.opacity)),
                    None => {
                        cr.fill_rect(0.0, 0.0, bw, bh, 0xFFE8_E8E8);
                        cr.frame_rect(0.0, 0.0, bw, bh, 0.75 * k, 0xFF9E_9E9E);
                    }
                }
            });
            cr.saved(|cr| {
                flips(cr);
                outline(cr, sh, bw, bh, k, false, true);
            });
        }
        if let Some(m) = &sh.media {
            // A play mark over the picture of a sound or a film.
            let r = (bw.min(bh) * 0.18).clamp(6.0 * k, 28.0 * k);
            cr.arc(bw / 2.0, bh / 2.0, r, 0.0, std::f64::consts::TAU);
            cr.color(0xA000_0000);
            let _ = cr.fill();
            cr.move_to(bw / 2.0 - r * 0.3, bh / 2.0 - r * 0.45);
            cr.line_to(bw / 2.0 + r * 0.5, bh / 2.0);
            cr.line_to(bw / 2.0 - r * 0.3, bh / 2.0 + r * 0.45);
            cr.close_path();
            cr.color(if m.kind == 0 { 0xFFFF_D9A0 } else { 0xFFFF_FFFF });
            let _ = cr.fill();
        }
        if let Some(t) = &sh.grid {
            slide_table::table(cr, t, bw, k, dark);
        } else if let Some(t) = &sh.table {
            plain_table(cr, sh, t, bw, bh, k, dark);
        }
        if let Some(c) = &sh.chart {
            chart_in(cr, c, bw, bh, k, if dark { 0xFFFF_FFFF } else { 0xFF33_3333 }, 18.0);
        }
        if !sh.lines.is_empty() {
            let own = match sh.look.as_ref().and_then(|l| l.fill.as_ref()) {
                Some(Fill::Solid(c)) if c >> 24 > 0x80 => Some(*c),
                Some(Fill::Linear { stops, .. } | Fill::Radial { stops, .. }) => stops.first().map(|s| s.1).filter(|c| c >> 24 > 0x80),
                Some(Fill::None) => None,
                _ => sh.fill.map(|c| c as u32).filter(|c| c >> 24 > 0x80),
            };
            slide_text::text(cr, sh, bw, bh, k, own.map_or(dark, |c| luminance(c) < 0.4));
        }
    });
}

pub(crate) fn chart_in(cr: &Context, c: &SChart, w: f64, h: f64, k: f64, ink: u32, size: f64) {
    cr.saved(|cr| {
        // The chart is laid out in points of the slide, so its text grows with the zoom.
        cr.scale(k, k);
        let made;
        let p = match &c.look {
            Some(p) => &**p,
            None => {
                let kind = match c.kind { 1 => Kind::Bar, 2 => Kind::Line, 3 => Kind::Pie, _ => Kind::Column };
                made = Plot::simple(kind, 0, &c.title, &c.categories, &c.series, &[]);
                &made
            }
        };
        chart::draw(cr, p, chart::Style { ink, font: None, size: c.look.is_some().then_some(size), back: None, frame: None }, 0.0, 0.0, w / k, h / k);
    });
}

/// A table whose file says no sizes (.odp): columns and rows are all the same.
fn plain_table(cr: &Context, sh: &SShape, rows: &[Vec<String>], w: f64, h: f64, k: f64, dark: bool) {
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if cols == 0 {
        return;
    }
    let (cw, rh) = (w / cols as f64, h / rows.len() as f64);
    let fills = sh.table_fill.as_ref();
    let line = sh.line.map_or(if dark { 0x80FF_FFFF } else { 0xFF80_8080 }, |c| c as u32);
    if fills.is_none() {
        cr.fill_rect(0.0, 0.0, w, rh, if dark { 0x33FF_FFFF } else { 0x1400_0000 });
    }
    for (r, cells) in rows.iter().enumerate() {
        for (c, t) in cells.iter().enumerate() {
            let (x, y) = (c as f64 * cw, r as f64 * rh);
            let f = fills.and_then(|f| f.get(r)?.get(c).copied().flatten()).map(|c| c as u32);
            if let Some(f) = f {
                cr.fill_rect(x, y, cw, rh, f);
            }
            let light = f.map_or(dark, |f| luminance(f) < 0.55);
            // The text wraps, and gets smaller only when its row is too low for it.
            let mut size = 18.0f64;
            let mut l;
            loop {
                l = fonts::layout(t, &fonts::desc(None, size, r == 0, false));
                l.set_width(units((cw / k - 10.0).max(4.0)));
                l.set_wrap(pango::WrapMode::WordChar);
                if fonts::size(&l).1 <= rh / k - 2.0 || size <= 5.0 {
                    break;
                }
                size *= 0.9;
            }
            cr.saved(|cr| {
                cr.rectangle(x, y, cw, rh);
                cr.clip();
                cr.translate(x + 5.0 * k, y + (rh - fonts::size(&l).1 * k).max(0.0) / 2.0);
                cr.scale(k, k);
                cr.color(if light { 0xFFFF_FFFF } else { INK });
                cr.text(0.0, 0.0, &l);
            });
        }
    }
    for r in 0..=rows.len() {
        cr.segment(0.0, r as f64 * rh, w, r as f64 * rh, 0.75 * k, line);
    }
    for c in 0..=cols {
        cr.segment(c as f64 * cw, 0.0, c as f64 * cw, h, 0.75 * k, line);
    }
}

/// A small picture of a shape for a menu, in the source colour of the context.
pub fn icon(cr: &Context, kind: &str, w: f64, h: f64, arrow: bool) {
    let o = geom::outline(kind, w as f32, h as f32, &[]);
    cr.set_line_width(1.3);
    cr.set_line_join(cairo::LineJoin::Round);
    for p in o.paths.iter().filter(|p| p.stroke || p.fill) {
        trace(cr, p);
        let _ = cr.stroke();
    }
    if arrow {
        if let Some([_, (from, tip)]) = ends_of(&o.paths) {
            trace(cr, &geom::arrow_head(1, from, tip, 1.6));
            let _ = cr.fill();
        }
    }
}
