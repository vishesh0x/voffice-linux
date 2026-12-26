//! The text of slides: paragraphs with their marks, indents and looks, placed in the box of a shape or a table cell.

use crate::fonts::{self, pt, units};
use crate::ink::Ink;
use cairo::Context;
use documents_core::slides::geom;
use documents_core::slides::model::{SLine, SPara, SRun, SShape};
use documents_core::symbols;
use std::rc::Rc;

const INK: u32 = 0xFF11_1111;

/// One paragraph of a shape's text as it is placed, in points of the slide from the corner of the shape. Text that is turned
/// in its shape has its places before the turn (see [`turn`]). Places in the text are bytes of [`SLine::words`].
pub struct TextLine {
    pub layout: pango::Layout,
    pub x: f64,
    pub y: f64,
    pub h: f64,
    /// How far the letters are under the place that the layout gives them, in `y` already.
    pub dy: f64,
    pub bullet: Option<(pango::Layout, f64)>,
    /// The picture that stands in place of the mark, and its side.
    pic: Option<(Rc<cairo::ImageSurface>, f64)>,
    /// Bytes of the layout before the words (a list number inside the text).
    before: usize,
    /// Where letters of a symbol font have other lengths in the layout: (byte of the words, byte of the layout).
    marks: Vec<(usize, usize)>,
}

/// How the text of a shape of `w` x `h` is turned: the middle of the turn and its angle in degrees, clockwise.
pub fn turn(sh: &SShape, w: f64, h: f64) -> Option<(f64, f64, f64)> {
    let a = (f64::from(sh.text_turn) + if sh.flip_v { 180.0 } else { 0.0 }).rem_euclid(360.0);
    if a < 0.01 || a > 359.99 {
        return None;
    }
    let (x, y, bw, bh) = area(sh, w, h);
    Some((x + bw / 2.0, y + bh / 2.0, a))
}

/// A point of the shape as a point of its text before the turn.
pub fn to_text(sh: &SShape, w: f64, h: f64, x: f64, y: f64) -> (f64, f64) {
    let Some((cx, cy, a)) = turn(sh, w, h) else { return (x, y) };
    let (sin, cos) = (-a).to_radians().sin_cos();
    (cx + (x - cx) * cos - (y - cy) * sin, cy + (x - cx) * sin + (y - cy) * cos)
}

/// Turns the context as the text of the shape is turned; its origin is the corner of the shape, and it is `k` pixels a point.
pub fn enter(cr: &Context, sh: &SShape, w: f64, h: f64, k: f64) {
    if let Some((cx, cy, a)) = turn(sh, w, h) {
        cr.translate(cx * k, cy * k);
        cr.rotate(a.to_radians());
        cr.translate(-cx * k, -cy * k);
    }
}

/// The part of the shape that holds text, before its insets: x, y, width, height.
fn area(sh: &SShape, w: f64, h: f64) -> (f64, f64, f64, f64) {
    if let Some(b) = sh.text_box {
        let b = b.map(f64::from);
        return (b[0] * w, b[1] * h, b[2] * w, b[3] * h);
    }
    // Some shapes keep their text in a smaller box (the inside of a circle or an arrow).
    let o = geom::outline(&sh.geom, w as f32, h as f32, &sh.adj);
    let (l, t, r, b) = o.text;
    if o.open || r <= l || b <= t { (0.0, 0.0, w, h) } else { (f64::from(l), f64::from(t), f64::from(r - l), f64::from(b - t)) }
}

/// The text of a layout for some words, with the letters of symbol fonts as the signs that they show.
fn shown(ln: &SLine) -> (String, Vec<(usize, usize)>) {
    let words = ln.words();
    let symbol = |f: &Option<String>| f.as_deref().filter(|f| symbols::is_symbol_font(f)).map(str::to_string);
    let whole = [SRun { end: words.len(), font: ln.font.clone(), ..Default::default() }];
    let runs = if ln.runs.is_empty() { &whole[..] } else { &ln.runs[..] };
    if runs.iter().all(|r| symbol(&r.font).is_none()) {
        return (words.to_string(), Vec::new());
    }
    let (mut out, mut marks, mut at) = (String::new(), Vec::new(), 0);
    for r in runs {
        let Some(t) = words.get(at..r.end.min(words.len())) else { continue };
        match symbol(&r.font) {
            Some(f) => {
                for (i, c) in t.char_indices() {
                    marks.push((at + i, out.len()));
                    out.push(symbols::sign(&f, c).unwrap_or(c));
                }
            }
            None => {
                marks.push((at, out.len()));
                out.push_str(t);
            }
        }
        at = r.end;
    }
    marks.push((at, out.len()));
    (out, marks)
}

impl TextLine {
    /// A place in the words as a byte of the layout, and back.
    fn inside(&self, at: usize) -> usize {
        let i = self.marks.partition_point(|m| m.0 <= at);
        let (from, to) = i.checked_sub(1).map_or((0, 0), |i| self.marks[i]);
        self.before + to + (at - from)
    }
    fn outside(&self, at: usize) -> usize {
        let at = at.saturating_sub(self.before);
        let i = self.marks.partition_point(|m| m.1 <= at);
        let (to, from) = i.checked_sub(1).map_or((0, 0), |i| self.marks[i]);
        to + (at - from)
    }

    /// Boxes behind a part of the line, in points of the slide from the corner of the shape.
    pub fn boxes(&self, from: usize, to: usize) -> Vec<(f64, f64, f64, f64)> {
        let (from, to) = (self.inside(from), self.inside(to));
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

    /// The caret before a place: (x, y, height).
    pub fn caret(&self, at: usize) -> (f64, f64, f64) {
        let r = self.layout.cursor_pos(self.inside(at).min(self.layout.text().len()) as i32).0;
        (self.x + pt(r.x()), self.y + pt(r.y()), pt(r.height()))
    }

    /// The place that is nearest to a point.
    pub fn at(&self, x: f64, y: f64) -> usize {
        let (_, i, t) = self.layout.xy_to_index(units(x - self.x), units((y - self.y).clamp(0.0, (self.h - 0.5).max(0.0))));
        let text = self.layout.text();
        let mut i = i as usize;
        for _ in 0..t {
            i += text.get(i..).and_then(|s| s.chars().next()).map_or(0, char::len_utf8);
        }
        self.outside(i.min(text.len()))
    }

    /// The row of the paragraph with a place: its first and last place, and whether it is the last row.
    pub fn row(&self, at: usize) -> Option<(usize, usize, bool)> {
        let (k, _) = self.layout.index_to_line_x(self.inside(at) as i32, false);
        let q = self.layout.line_readonly(k)?;
        let (a, b) = (q.start_index() as usize, (q.start_index() + q.length()) as usize);
        Some((self.outside(a), self.outside(b), k + 1 >= self.layout.line_count()))
    }
}

/// The place in the text of a shape that is nearest to a point: (paragraph, byte of its words).
pub fn text_at(lines: &[TextLine], x: f64, y: f64) -> (usize, usize) {
    // With columns, the paragraphs of the column under the point.
    let near = |l: &TextLine| y < l.y + l.h && x < l.x + pt(l.layout.width().max(0)).max(1.0);
    let columns = lines.windows(2).any(|w| w[1].y < w[0].y);
    let hit = if columns { lines.iter().position(near) } else { None };
    let Some(i) = hit.or_else(|| lines.iter().position(|l| y < l.y + l.h)).or(lines.len().checked_sub(1)) else { return (0, 0) };
    (i, lines[i].at(x, y))
}

fn rgb16(c: u32) -> [u16; 3] {
    [16, 8, 0].map(|s| ((c >> s) & 0xFF) as u16 * 257)
}

/// The looks of the parts of a line. Places in `runs` count from the words; `place` gives their byte in the layout.
fn looks(ln: &SLine, scale: f64, before: usize, len: usize, place: &dyn Fn(usize) -> usize) -> pango::AttrList {
    let a = fonts::no_hyphens();
    let put = |mut x: pango::Attribute, from: usize, to: usize| {
        x.set_start_index(from as u32);
        x.set_end_index(to as u32);
        a.insert(x);
    };
    let under = || pango::Attribute::from(pango::AttrInt::new_underline(pango::Underline::SingleLine));
    if ln.runs.is_empty() {
        if ln.underline {
            put(under(), before, len);
        }
        return a;
    }
    let mut from = 0;
    for r in &ln.runs {
        let (x, y) = (place(from), place(r.end).min(len));
        from = r.end;
        if x >= y {
            continue;
        }
        let part = if r.rise != 0 { 0.66 } else { 1.0 };
        let size = (f64::from(r.size_pt) * scale).max(1.0);
        put(pango::AttrFontDesc::new(&fonts::desc(plain_font(r.font.as_deref()), size * part, r.bold, r.italic)).into(), x, y);
        if r.rise != 0 {
            put(pango::AttrInt::new_rise(units(size * f64::from(r.rise) / 100.0)).into(), x, y);
        }
        if r.underline {
            put(under(), x, y);
        }
        if r.strike {
            put(pango::AttrInt::new_strikethrough(true).into(), x, y);
        }
        match r.caps {
            1 => put(pango::AttrInt::new_variant(pango::Variant::SmallCaps).into(), x, y),
            2 => put(pango::AttrInt::new_text_transform(pango::TextTransform::Uppercase).into(), x, y),
            _ => {}
        }
        if r.letter_pt != 0.0 {
            put(pango::AttrInt::new_letter_spacing(units(f64::from(r.letter_pt) * scale)).into(), x, y);
        }
        if let Some(c) = r.back {
            let [q, g, b] = rgb16(c as u32);
            put(pango::AttrColor::new_background(q, g, b).into(), x, y);
        }
        if let Some(c) = r.color {
            let c = c as u32;
            let [q, g, b] = rgb16(c);
            put(pango::AttrColor::new_foreground(q, g, b).into(), x, y);
            if c >> 24 != 0xFF {
                put(pango::AttrInt::new_foreground_alpha(((c >> 24) as u16 * 257).max(1)).into(), x, y);
            }
        }
    }
    a
}

/// A symbol font is not on this computer, and its signs are in the text as Unicode, so the text takes a usual font.
fn plain_font(f: Option<&str>) -> Option<&str> {
    f.filter(|f| !symbols::is_symbol_font(f))
}

/// The tab stops of a paragraph whose first line starts `from` points after the start of the text.
fn tabs(p: &SPara, from: f64, width: f64) -> pango::TabArray {
    let mut at: Vec<(f64, u8)> = p.tabs.iter().map(|t| (f64::from(t.0), t.1)).filter(|t| t.0 > from).collect();
    at.sort_by(|a, b| a.0.total_cmp(&b.0));
    let step = if p.tab_step > 0.0 { f64::from(p.tab_step).max(1.0) } else { 72.0 };
    let mut x = (at.last().map_or(from, |t| t.0) / step).floor() * step + step;
    while at.len() < 60 && x < width + from + step {
        at.push((x, 0));
        x += step;
    }
    let mut out = pango::TabArray::new(at.len() as i32, false);
    for (i, (x, kind)) in at.iter().enumerate() {
        let align = match kind { 1 => pango::TabAlign::Center, 2 => pango::TabAlign::Right, 3 => pango::TabAlign::Decimal, _ => pango::TabAlign::Left };
        out.set_tab(i as i32, align, units(x - from));
        if *kind == 3 {
            out.set_decimal_point(i as i32, '.');
        }
    }
    out
}

/// The height of a line of PowerPoint, as a share of the size of its letters.
const EVEN: f64 = 1.2;

/// Lays out one paragraph in a column of `width` points. Gives it with its x from the left of the column and no y.
fn paragraph(ln: &SLine, sh: &SShape, width: f64, scale: f64) -> TextLine {
    let size = (f64::from(ln.size_pt) * scale).max(1.0);
    let para = ln.para.as_deref();
    let (words, marks) = shown(ln);
    // A list number hangs before the text when the file says where the text starts.
    let hung = para.is_some() || ln.prefix.is_empty();
    let before = if hung { 0 } else { ln.prefix.len() };
    let text = if hung { words } else { format!("{}{words}", ln.prefix) };
    let l = fonts::layout(&text, &fonts::desc(plain_font(ln.font.as_deref()), size, ln.bold, ln.italic));
    let mut out = TextLine { layout: l, x: 0.0, y: 0.0, h: 0.0, dy: 0.0, bullet: None, pic: None, before, marks };
    let l = &out.layout;
    if ln.underline || !ln.runs.is_empty() {
        l.set_attributes(Some(&looks(ln, scale, before, text.len(), &|at| out.inside(at))));
    }
    let rtl = para.is_some_and(|p| p.rtl);
    if para.is_some() {
        // The sides are the ones of the page: the text does not change them, only the setting of the file.
        l.set_auto_dir(false);
        if rtl {
            let ctx = fonts::context_rtl();
            let copy = pango::Layout::new(&ctx);
            copy.set_font_description(l.font_description().as_ref());
            copy.set_attributes(l.attributes().as_ref());
            copy.set_text(&l.text());
            copy.set_auto_dir(false);
            out.layout = copy;
        }
    } else {
        l.set_auto_dir(true);
    }
    let l = &out.layout;
    let align = if ln.align >= 0 { ln.align } else { i32::from(sh.center) };
    l.set_justify(para.is_some_and(|p| p.justify));
    l.set_alignment(match align { 1 => pango::Alignment::Center, 2 => pango::Alignment::Right, _ => pango::Alignment::Left });
    let bold = ln.runs.first().map_or(ln.bold, |r| r.bold);
    let mark = if ln.bullet {
        let own = para.map_or(0.0, |p| f64::from(p.mark_size));
        let msize = if own > 0.0 { size * own } else if own < 0.0 { -own * scale } else { size };
        let font = para.and_then(|p| p.mark_font.as_deref()).or(ln.font.as_deref());
        Some(fonts::layout(&ln.bullet_char, &fonts::desc(plain_font(font), msize, false, false)))
    } else if hung && !ln.prefix.is_empty() {
        Some(fonts::layout(ln.prefix.trim_end(), &fonts::desc(plain_font(ln.font.as_deref()), size, bold, ln.italic)))
    } else {
        None
    };
    if let Some(p) = para.and_then(|p| p.mark_pic.as_ref()) {
        let side = mark.as_ref().map_or(size, |m| fonts::size(m).1) * 0.7;
        out.pic = crate::pics::get(&p.bytes).map(|s| (s, side));
    }
    let l = &out.layout;
    // Where the text starts, where its first line starts, and where the mark stands, from the start side of the column.
    let (start, first, mark_at, end) = match para {
        Some(p) => {
            let (m, i) = (f64::from(p.margin) * scale_of(sh, scale), f64::from(p.indent) * scale_of(sh, scale));
            let at = (m + i).max(0.0);
            let first = match &mark {
                // The text goes after the mark, at the place of the other lines when the mark leaves room for that.
                Some(b) => {
                    let after = at + fonts::size(b).0;
                    if after <= m { m } else { after + size * 0.25 }
                }
                None => at,
            };
            (m, first, at, f64::from(p.end_margin))
        }
        None => {
            let at = f64::from(ln.level) * 27.0 * scale;
            let m = at + if ln.bullet { size * 1.1 } else { 0.0 };
            (m, m, at, 0.0)
        }
    };
    let left = start.min(first);
    let avail = (width - left - end).max(4.0);
    out.x = if rtl { end } else { left };
    if sh.wrap || ln.text.contains('\n') || para.is_some_and(|_| align != 0 && ln.text.contains('\t')) {
        l.set_width(units(avail));
        l.set_wrap(pango::WrapMode::WordChar);
        if (first - start).abs() > 0.01 {
            l.set_indent(units(first - start));
        }
    } else {
        // One line, as wide as it needs; it stays placed by its alignment.
        out.x += match align { 1 => (avail - fonts::size(l).0) / 2.0, 2 => avail - fonts::size(l).0, _ => 0.0 };
        out.x += if rtl { 0.0 } else { first - left };
    }
    if let Some(p) = para.filter(|_| ln.text.contains('\t')) {
        l.set_tabs(Some(&tabs(p, first, width)));
    }
    let line_pt = para.map_or(0.0, |p| f64::from(p.line_pt)) * scale;
    let spacing = f64::from(ln.spacing.clamp(0.3, 10.0));
    if line_pt > 0.0 {
        let a = l.attributes().unwrap_or_else(fonts::no_hyphens);
        a.insert(pango::AttrInt::new_line_height_absolute(units(line_pt)));
        l.set_attributes(Some(&a));
    } else if para.is_some_and(|p| p.even) {
        // Each part of the text makes its line as high as its own letters need.
        let a = l.attributes().unwrap_or_else(fonts::no_hyphens);
        let high = |s: f64| pango::AttrInt::new_line_height_absolute(units(s * EVEN * spacing));
        a.insert(high(size));
        let (mut from, mut top) = (0, 0.0f64);
        let end = l.line_readonly(0).map_or(0, |q| q.length().max(0) as usize);
        for r in &ln.runs {
            let (x, y) = (out.inside(from), out.inside(r.end).min(text.len()));
            from = r.end;
            let s = (f64::from(r.size_pt) * scale).max(1.0);
            if x < y {
                let mut h = high(s);
                h.set_start_index(x as u32);
                h.set_end_index(y as u32);
                a.insert(h);
                if x < end {
                    top = top.max(s);
                }
            }
        }
        l.set_attributes(Some(&a));
        let top = if top > 0.0 { top } else { size };
        // The letters stand on a line one size under the top; more or less space goes over them.
        out.dy = top * (1.0 + EVEN * (spacing - 1.0)) - pt(l.baseline());
        if text.is_empty() {
            out.dy = 0.0;
        }
    } else if (spacing - 1.0).abs() > 0.001 {
        l.set_line_spacing(spacing as f32);
    }
    out.h = if text.is_empty() && para.is_some_and(|p| p.even) { size * EVEN * spacing } else { fonts::size(l).1 };
    out.bullet = mark.map(|b| {
        let r = l.index_to_pos(0);
        let x = if rtl {
            // The mark is at the right of the text.
            out.x + pt(r.x()) + (first - mark_at) - fonts::size(&b).0
        } else {
            out.x + pt(r.x().min(r.x() + r.width())) - (first - mark_at)
        };
        (b, x)
    });
    out
}

/// Text that shrinks to fit keeps its indents; only a very small text pulls them in.
fn scale_of(sh: &SShape, scale: f64) -> f64 {
    if sh.text_fit == -1 { scale } else { 1.0 }
}

/// The text of a shape laid out in its box of `w` x `h` points.
pub fn text_lines(sh: &SShape, w: f64, h: f64) -> Vec<TextLine> {
    let (ax, ay, aw, ah) = area(sh, w, h);
    // Text that runs up or down has its width along the height of the shape.
    let across = (f64::from(sh.text_turn).rem_euclid(180.0) - 90.0).abs() < 45.0;
    let (bw, bh) = if across { (ah, aw) } else { (aw, ah) };
    let (bx, by) = (ax + (aw - bw) / 2.0, ay + (ah - bh) / 2.0);
    let ins: Vec<f64> = if sh.insets.len() == 4 { sh.insets.iter().map(|v| f64::from(*v)).collect() } else { vec![7.2, 3.6, 7.2, 3.6] };
    let ins = match (across, sh.text_turn as i32) {
        // The insets belong to the sides of the shape: the top of text that runs down is at the right.
        (true, 90) => vec![ins[1], ins[2], ins[3], ins[0]],
        (true, _) => vec![ins[3], ins[0], ins[1], ins[2]],
        _ => ins,
    };
    let (left, top) = (bx + ins[0], by + ins[1]);
    let inner_w = (bw - ins[0] - ins[2]).max(4.0);
    let inner_h = bh - ins[1] - ins[3];
    let columns = sh.columns.0.clamp(1, 16) as usize;
    let gap = f64::from(sh.columns.1);
    let col_w = ((inner_w - gap * (columns - 1) as f64) / columns as f64).max(4.0);
    // LibreOffice shrinks a text to whole points of its largest letters. It keeps the space between paragraphs, and it does not
    // count empty paragraphs at the end.
    let whole = sh.text_fit == 1;
    let last = sh.lines.iter().rposition(|l| !whole || !l.text.trim().is_empty()).unwrap_or(0);
    let lay = |scale: f64| -> (Vec<TextLine>, f64) {
        let mut out: Vec<TextLine> = Vec::new();
        let (mut y, mut col) = (0.0, 0);
        let mut total = 0.0f64;
        for (i, ln) in sh.lines.iter().enumerate() {
            let mut t = paragraph(ln, sh, col_w, scale);
            let size = (f64::from(ln.size_pt) * scale).max(1.0);
            let spacing = f64::from(ln.spacing.clamp(0.3, 10.0));
            let line_pt = ln.para.as_ref().map_or(0.0, |p| p.line_pt);
            // The space of a line is above it, but for the first line of the text.
            if i > 0 && line_pt <= 0.0 && !ln.para.as_ref().is_some_and(|p| p.even) && (spacing - 1.0).abs() > 0.001 && ln.para.is_some() {
                y += (spacing - 1.0) * t.h / (1.0 + f64::from(t.layout.line_count() - 1).max(0.0) * spacing);
            } else if ln.para.is_none() && t.layout.line_count() == 1 {
                t.h *= spacing.clamp(0.7, 1.0);
            }
            if columns > 1 && col + 1 < columns && y > 0.0 && y + t.h > inner_h + 0.5 {
                col += 1;
                y = 0.0;
            }
            let x0 = left + col as f64 * (col_w + gap);
            t.x += x0;
            t.y = y;
            if let Some(b) = &mut t.bullet {
                b.1 += x0;
            }
            y += t.h;
            if i <= last {
                total = total.max(y);
            }
            out.push(t);
            if let Some(n) = sh.lines.get(i + 1) {
                y += if ln.para.is_none() && ln.space_after < 0.0 && n.space_before < 0.0 {
                    size * 0.2
                } else {
                    (f64::from(ln.space_after.max(0.0)) + f64::from(n.space_before.max(0.0))) * if whole { 1.0 } else { scale }
                };
            }
        }
        (out, total)
    };
    let (mut out, mut total) = lay(1.0);
    let fits = |total: f64| total <= inner_h + 0.5;
    if whole && !fits(total) && inner_h > 4.0 {
        let largest = f64::from(sh.lines.iter().flat_map(|l| l.runs.iter().map(|r| r.size_pt).chain([l.size_pt])).fold(1.0f32, f32::max));
        let gaps: f64 = sh.lines.windows(2).take(last).map(|n| f64::from(n[0].space_after.max(0.0)) + f64::from(n[1].space_before.max(0.0))).sum();
        // Smaller letters can only join lines, so this size or a larger one fits.
        let mut n = (largest * (inner_h - gaps).max(1.0) / (total - gaps).max(1.0)).floor().clamp(1.0, 400.0);
        (out, total) = lay(n / largest);
        while !fits(total) && n > 1.0 {
            n -= 1.0;
            (out, total) = lay(n / largest);
        }
        while n + 1.0 < largest {
            let more = lay((n + 1.0) / largest);
            if !fits(more.1) {
                break;
            }
            n += 1.0;
            (out, total) = more;
        }
    } else if sh.text_fit == -1 {
        let mut scale = 1.0;
        for _ in 0..24 {
            if fits(total) {
                break;
            }
            scale *= if total > inner_h * 1.3 { 0.93 } else { 0.97 };
            (out, total) = lay(scale);
        }
    }
    let anchor = if sh.anchor >= 0 { sh.anchor } else { i32::from(sh.center) };
    let y0 = match anchor { 1 => top + (inner_h - total) / 2.0, 2 => top + inner_h - total, _ => top };
    // A block in the middle: its widest line is as far from the left as from the right.
    let x0 = if sh.block_center && columns == 1 {
        let used = out.iter().map(|t| t.x - left + pt(t.layout.logical_width())).fold(0.0, f64::max);
        ((inner_w - used) / 2.0).max(0.0)
    } else {
        0.0
    };
    for t in &mut out {
        t.y += y0 + t.dy;
        if x0 > 0.0 && t.layout.alignment() == pango::Alignment::Left {
            t.x += x0;
            if let Some(b) = &mut t.bullet {
                b.1 += x0;
            }
        }
    }
    out
}

/// Draws the text of a shape of `w` x `h` pixels, `k` pixels a point.
pub fn text(cr: &Context, sh: &SShape, w: f64, h: f64, k: f64, dark: bool) {
    cr.saved(|cr| {
        enter(cr, sh, w / k, h / k, k);
        cr.scale(k, k);
        for (t, ln) in text_lines(sh, w / k, h / k).iter().zip(&sh.lines) {
            let ink = ln.color.map_or(if dark { 0xFFFF_FFFF } else { INK }, |c| c as u32);
            cr.color(ink);
            cr.text(t.x, t.y, &t.layout);
            if let (Some((_, x)), Some((s, side))) = (&t.bullet, &t.pic) {
                let (w, h) = (f64::from(s.width()), f64::from(s.height()));
                let k = side / w.max(h).max(1.0);
                crate::pics::draw(cr, s, *x, t.y + pt(t.layout.baseline()) - h * k, w * k, h * k, crate::pics::Crop::default(), 1.0);
            } else if let Some((b, x)) = &t.bullet {
                if let Some(c) = ln.para.as_ref().and_then(|p| p.mark_color) {
                    cr.color(c as u32);
                }
                cr.text(*x, t.y + pt(t.layout.baseline()) - pt(b.baseline()), b);
            }
        }
    });
}

trait Wide {
    fn logical_width(&self) -> i32;
}
impl Wide for pango::Layout {
    /// The width of the widest line, not of the box that it wraps in.
    fn logical_width(&self) -> i32 {
        self.extents().1.x() + self.extents().1.width()
    }
}
