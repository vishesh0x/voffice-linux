//! Draws slides: shapes with the core's outlines, their fills, lines and shadows, pictures, tables, charts and text.

use crate::chart;
use documents_core::plot::{Kind, Plot};
use crate::fonts::{self, pt, units};
use crate::ink::{luminance, rgba, Ink};
use crate::pics;
use cairo::Context;

use documents_core::slides::geom::{self, PathCmd, SubPath};
use documents_core::slides::model::{Deck, SChart, SLine, SShape, SlideM};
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
    let stops = |g: &cairo::Gradient, l: &[(f32, u32)]| {
        for (at, c) in l {
            let (r, gr, b, a) = rgba(shaded(*c, shade));
            g.add_color_stop_rgba(f64::from(*at), r, gr, b, a);
        }
    };
    match sh.look.as_ref().and_then(|l| l.fill.as_ref()) {
        Some(Fill::None) => None,
        Some(Fill::Linear { angle_deg, stops: l }) if l.len() > 1 => {
            let g = rules::gradient_line(*angle_deg, w as f32, h as f32).map(f64::from);
            let p = cairo::LinearGradient::new(g[0], g[1], g[2], g[3]);
            stops(&p, l);
            let _ = cr.set_source(&p);
            Some(l[0].1)
        }
        Some(Fill::Radial { stops: l }) if l.len() > 1 => {
            let p = cairo::RadialGradient::new(w / 2.0, h / 2.0, 0.0, w / 2.0, h / 2.0, f64::from(rules::radial_radius(w as f32, h as f32)));
            stops(&p, l);
            let _ = cr.set_source(&p);
            Some(l[0].1)
        }
        Some(Fill::Solid(c)) => {
            cr.color(shaded(*c, shade));
            (c >> 24 != 0).then_some(*c)
        }
        _ => {
            let c = sh.fill? as u32;
            cr.color(shaded(c, shade));
            (c >> 24 != 0).then_some(c)
        }
    }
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
            trace(cr, p);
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
                    for p in o.paths.iter().filter(|p| p.fill).take(1) {
                        trace(cr, p);
                        cr.clip();
                    }
                }
                let c = sh.crop.unwrap_or_default();
                let crop = pics::Crop { l: f64::from(c.left), t: f64::from(c.top), r: f64::from(c.right), b: f64::from(c.bottom) };
                match pics::get(&img.bytes) {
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
        if let Some(t) = &sh.table {
            table(cr, sh, t, bw, bh, k, dark);
        }
        if let Some(c) = &sh.chart {
            chart_in(cr, c, bw, bh, k, if dark { 0xFFFF_FFFF } else { 0xFF33_3333 }, 18.0);
        }
        if !sh.lines.is_empty() {
            let own = match sh.look.as_ref().and_then(|l| l.fill.as_ref()) {
                Some(Fill::Solid(c)) if c >> 24 > 0x80 => Some(*c),
                Some(Fill::Linear { stops, .. } | Fill::Radial { stops }) => stops.first().map(|s| s.1),
                Some(Fill::None) => None,
                _ => sh.fill.map(|c| c as u32).filter(|c| c >> 24 > 0x80),
            };
            text(cr, sh, bw, bh, k, own.map_or(dark, |c| luminance(c) < 0.4));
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

fn table(cr: &Context, sh: &SShape, rows: &[Vec<String>], w: f64, h: f64, k: f64, dark: bool) {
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

/// One paragraph of a shape's text as it is placed: in points of the slide, from the corner of the shape.
pub struct TextLine {
    pub layout: pango::Layout,
    pub x: f64,
    pub y: f64,
    pub h: f64,
    pub bullet: Option<(pango::Layout, f64)>,
}

/// The looks of the parts of a line, for a line that is not all the same.
fn looks(ln: &SLine, scale: f64) -> pango::AttrList {
    let a = fonts::no_hyphens();
    let put = |mut x: pango::Attribute, from: usize, to: usize| {
        x.set_start_index(from as u32);
        x.set_end_index(to as u32);
        a.insert(x);
    };
    let under = || pango::Attribute::from(pango::AttrInt::new_underline(pango::Underline::SingleLine));
    if ln.runs.len() < 2 {
        if ln.underline {
            put(under(), 0, ln.text.len());
        }
        return a;
    }
    // Places in `runs` count from the words after a list number.
    let (base, mut from) = (ln.prefix.len(), 0);
    for r in &ln.runs {
        let (x, y) = (base + from, (base + r.end).min(ln.text.len()));
        from = r.end;
        if x >= y {
            continue;
        }
        put(pango::AttrFontDesc::new(&fonts::desc(r.font.as_deref(), (f64::from(r.size_pt) * scale).max(1.0), r.bold, r.italic)).into(), x, y);
        if r.underline {
            put(under(), x, y);
        }
        if let Some(c) = r.color {
            let c = c as u32;
            let f = |s: u32| ((c >> s) & 0xFF) as u16 * 257;
            put(pango::AttrColor::new_foreground(f(16), f(8), f(0)).into(), x, y);
            if c >> 24 != 0xFF {
                put(pango::AttrInt::new_foreground_alpha(f(24).max(1)).into(), x, y);
            }
        }
    }
    a
}

impl TextLine {
    /// Boxes behind a part of the line (bytes of its layout), in points of the slide from the corner of the shape.
    pub fn boxes(&self, from: usize, to: usize) -> Vec<(f64, f64, f64, f64)> {
        let mut out = Vec::new();
        let mut it = self.layout.iter();
        loop {
            if let Some(l) = it.line_readonly() {
                let (a, b) = (l.start_index() as usize, (l.start_index() + l.length()) as usize);
                if from <= b && to >= a && from < to {
                    let (_, r) = it.line_extents();
                    let x = l.x_ranges(from.max(a) as i32, to.min(b) as i32);
                    out.extend(x.chunks(2).filter(|c| c.len() == 2).map(|c| (self.x + pt(c[0]), self.y + pt(r.y()), pt(c[1] - c[0]), pt(r.height()))));
                }
            }
            if !it.next_line() {
                return out;
            }
        }
    }

    /// The caret before a byte of the layout: (x, y, height).
    pub fn caret(&self, at: usize) -> (f64, f64, f64) {
        let r = self.layout.cursor_pos(at.min(self.layout.text().len()) as i32).0;
        (self.x + pt(r.x()), self.y + pt(r.y()), pt(r.height()))
    }

    /// The byte of the layout that is nearest to a point.
    pub fn at(&self, x: f64, y: f64) -> usize {
        let (_, i, t) = self.layout.xy_to_index(units(x - self.x), units((y - self.y).clamp(0.0, (self.h - 0.5).max(0.0))));
        let text = self.layout.text();
        let mut i = i as usize;
        for _ in 0..t {
            i += text.get(i..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8);
        }
        i.min(text.len())
    }
}

/// The place in the text of a shape that is nearest to a point: (paragraph, byte of its words).
pub fn text_at(lines: &[TextLine], sh: &SShape, x: f64, y: f64) -> (usize, usize) {
    let Some(i) = lines.iter().position(|l| y < l.y + l.h).or(lines.len().checked_sub(1)) else { return (0, 0) };
    (i, lines[i].at(x, y).saturating_sub(sh.lines.get(i).map_or(0, |l| l.prefix.len())))
}

/// The text of a shape laid out in its box of `w` x `h` points.
pub fn text_lines(sh: &SShape, w: f64, h: f64) -> Vec<TextLine> {
    let ins: Vec<f64> = if sh.insets.len() == 4 { sh.insets.iter().map(|v| f64::from(*v)).collect() } else { vec![7.2, 3.6, 7.2, 3.6] };
    // Some shapes keep their text in a smaller box (the inside of a circle or an arrow).
    let o = geom::outline(&sh.geom, w as f32, h as f32, &sh.adj);
    let (tl, tt, tr, tb) = o.text;
    let area = if o.open || tr <= tl || tb <= tt { (0.0, 0.0, w, h) } else { (f64::from(tl), f64::from(tt), f64::from(tr), f64::from(tb)) };
    let (left, top) = (area.0 + ins[0], area.1 + ins[1]);
    let inner_w = (area.2 - area.0 - ins[0] - ins[2]).max(4.0);
    let inner_h = area.3 - area.1 - ins[1] - ins[3];
    let shrink = matches!(sh.text_fit, -1 | 1);
    let mut scale = 1.0f64;
    let mut out;
    let mut total;
    let mut tries = 0;
    loop {
        out = Vec::new();
        let mut y = 0.0;
        for (i, ln) in sh.lines.iter().enumerate() {
            let size = (f64::from(ln.size_pt) * scale).max(1.0);
            let d = fonts::desc(ln.font.as_deref(), size, ln.bold, ln.italic);
            let l = fonts::layout(&ln.text, &d);
            if ln.underline || ln.runs.len() > 1 {
                l.set_attributes(Some(&looks(ln, scale)));
            }
            let indent = f64::from(ln.level) * 27.0 * scale + if ln.bullet { size * 1.1 } else { 0.0 };
            let avail = (inner_w - indent).max(4.0);
            let align = if ln.align >= 0 { ln.align } else { i32::from(sh.center) };
            l.set_alignment(match align { 1 => pango::Alignment::Center, 2 => pango::Alignment::Right, _ => pango::Alignment::Left });
            l.set_auto_dir(true);
            let mut shift = 0.0;
            if sh.wrap || ln.text.contains('\n') {
                l.set_width(units(avail));
                l.set_wrap(pango::WrapMode::WordChar);
            } else {
                // One line, as wide as it needs; it stays placed by its alignment.
                shift = match align { 1 => (avail - fonts::size(&l).0) / 2.0, 2 => avail - fonts::size(&l).0, _ => 0.0 };
            }
            let spacing = f64::from(ln.spacing.clamp(0.3, 5.0));
            if (spacing - 1.0).abs() > 0.01 {
                l.set_line_spacing(spacing as f32);
            }
            let (_, lh) = fonts::size(&l);
            let lh = lh * if l.line_count() == 1 { spacing.clamp(0.7, 1.0) } else { 1.0 };
            let bullet = ln.bullet.then(|| {
                let b = fonts::layout(&ln.bullet_char, &fonts::desc(ln.font.as_deref(), size, false, false));
                let first = pt(l.index_to_pos(0).x());
                (b, left + indent - size * 1.1 + first)
            });
            out.push(TextLine { layout: l, x: left + indent + shift, y, h: lh, bullet });
            let next = sh.lines.get(i + 1);
            let gap = if ln.space_after < 0.0 && next.is_none_or(|n| n.space_before < 0.0) {
                size * 0.2
            } else {
                (f64::from(ln.space_after.max(0.0)) + next.map_or(0.0, |n| f64::from(n.space_before.max(0.0)))) * scale
            };
            y += lh + if next.is_some() { gap } else { 0.0 };
        }
        total = y;
        tries += 1;
        if !shrink || total <= inner_h + 0.5 || tries > 14 {
            break;
        }
        scale *= 0.93;
    }
    let anchor = if sh.anchor >= 0 { sh.anchor } else { i32::from(sh.center) };
    let y0 = match anchor { 1 => top + (inner_h - total) / 2.0, 2 => top + inner_h - total, _ => top };
    out.iter_mut().for_each(|l| l.y += y0);
    out
}

fn text(cr: &Context, sh: &SShape, w: f64, h: f64, k: f64, dark: bool) {
    cr.saved(|cr| {
        cr.scale(k, k);
        for (t, ln) in text_lines(sh, w / k, h / k).iter().zip(&sh.lines) {
            cr.color(ln.color.map_or(if dark { 0xFFFF_FFFF } else { INK }, |c| c as u32));
            cr.text(t.x, t.y, &t.layout);
            if let Some((b, x)) = &t.bullet {
                cr.text(*x, t.y + pt(t.layout.baseline()) - pt(b.baseline()), b);
            }
        }
    });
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
