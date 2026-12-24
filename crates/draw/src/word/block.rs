//! Paragraphs, tables, pictures and text boxes laid out for a width. Nothing here knows about pages.

use crate::fonts::{self, pt, units};
use crate::pics;
use pango::prelude::FontExt;
use documents_core::doc::{lists, Doc, Edge, Look, PStyle, Para, Run, Table, TextBox};
use std::hash::{Hash, Hasher};
use std::rc::Rc;

pub const LINK: u32 = 0xFF11_55CC;
/// Tracked changes: inserted and deleted text.
pub const INSERTED: u32 = 0xFF1B_7A3D;
pub const DELETED: u32 = 0xFFB3_261E;

/// A number for each layout that is made. The address of a layout cannot name it, because memory is used again.
fn next_id() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// One line of a paragraph. Distances are from the top left of the paragraph's text.
#[derive(Clone, Debug)]
pub struct Line {
    pub line: pango::LayoutLine,
    pub start: usize,
    pub len: usize,
    pub x: f64,
    pub width: f64,
    pub top: f64,
    pub height: f64,
    /// From the top of the line to its baseline.
    pub base: f64,
    /// Notes (footnote number from 1) whose mark is on this line.
    pub notes: Vec<usize>,
}

/// A paragraph of text laid out.
pub struct ParaLay {
    pub id: u64,
    pub layout: pango::Layout,
    pub lines: Vec<Line>,
    /// From the left edge of the column to the text.
    pub x: f64,
    pub label: Option<(pango::Layout, f64)>,
    pub before: f64,
    pub after: f64,
    pub height: f64,
    pub text_len: usize,
    pub rule: u32,
    /// The colour of text that has no colour of its own.
    pub ink: u32,
    pub mark: Option<(u64, Rc<cairo::ImageSurface>, f64, f64, f64)>,
    /// The big first letter: its layout and size. The text's first letter is drawn clear under it.
    pub drop_cap: Option<(pango::Layout, f64, f64)>,
    /// Stretches with two lines through them: start, end, size, colour.
    pub double_strikes: Vec<(usize, usize, f64, u32)>,
}

pub struct CellLay {
    pub r: usize,
    pub c: usize,
    pub rs: usize,
    pub cs: usize,
    pub x: f64,
    pub w: f64,
    pub blocks: Vec<Block>,
    pub content: f64,
    pub shade: u32,
    pub valign: i32,
    pub notes: Vec<usize>,
}

/// A table laid out: column edges, row tops, and its cells.
pub struct TableLay {
    pub id: u64,
    pub xs: Vec<f64>,
    /// Row tops, and the bottom of the last row at the end.
    pub ys: Vec<f64>,
    pub cells: Vec<CellLay>,
    pub pad: f64,
    pub borders: bool,
    pub border_style: i32,
    pub lines: Vec<Edge>,
    pub repeat_header: bool,
}

impl TableLay {
    pub fn rows(&self) -> usize {
        self.ys.len() - 1
    }
    pub fn height(&self) -> f64 {
        *self.ys.last().unwrap_or(&0.0)
    }
    /// The cell that covers a grid position.
    pub fn at(&self, r: usize, c: usize) -> Option<&CellLay> {
        self.cells.iter().find(|k| (k.r..k.r + k.rs).contains(&r) && (k.c..k.c + k.cs).contains(&c))
    }
    /// How far the content of a cell sits under the top of its row (the pad and the vertical alignment).
    pub fn content_y(&self, k: &CellLay) -> f64 {
        let room = self.ys[(k.r + k.rs).min(self.rows())] - self.ys[k.r] - k.content - self.pad;
        self.pad / 2.0 + room.max(0.0) * match k.valign { 1 => 0.5, 2 => 1.0, _ => 0.0 }
    }
}

pub struct PicLay {
    pub id: u64,
    pub key: u64,
    pub surface: Option<Rc<cairo::ImageSurface>>,
    /// The box on the page (after a turn), from the left edge of the column.
    pub x: f64,
    pub w: f64,
    pub h: f64,
    pub crop: pics::Crop,
    pub rotation: i32,
}

pub struct BoxLay {
    pub id: u64,
    pub x: f64,
    pub w: f64,
    pub h: f64,
    pub shape: i32,
    pub fill: u32,
    pub text: pango::Layout,
}

#[derive(Clone)]
pub enum BlockKind {
    Text(Rc<ParaLay>),
    Table(Rc<TableLay>),
    Picture(Rc<PicLay>),
    Box(Rc<BoxLay>),
}

/// A laid-out paragraph of a story, `y` from the top of its cell (0 in the body of a document).
#[derive(Clone)]
pub struct Block {
    pub para: usize,
    pub y: f64,
    pub h: f64,
    pub kind: BlockKind,
}

/// What a layout needs to know besides the paragraph itself.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub doc: &'a Doc,
    /// Tracked changes are shown with colours; without this the text looks as if all changes were accepted.
    pub show_changes: bool,
}

fn argb(c: i32) -> u32 {
    c as u32
}

fn rgb16(c: u32) -> (u16, u16, u16) {
    let f = |s: u32| ((c >> s) & 0xFF) as u16 * 257;
    (f(16), f(8), f(0))
}

/// The bytes of a run as shown. Every char keeps its length, so that positions in the layout are positions in the text.
fn push_shown(out: &mut String, t: &str) {
    for ch in t.chars() {
        match ch {
            '\0' => out.push(' '),
            // Pango breaks lines at these too, but draws a box for some of them.
            '\u{0B}' | '\u{0C}' | '\r' => out.push('\n'),
            c => out.push(c),
        }
    }
}

/// Pango attributes for the runs of a paragraph. Gives the text, the attributes and the double strikes.
fn attributes(runs: &[Run], look: &Look, env: Env) -> (String, pango::AttrList, Vec<(usize, usize, f64, u32)>) {
    let list = fonts::no_hyphens();
    let mut text = String::new();
    let mut doubles = Vec::new();
    for r in runs {
        if !env.show_changes && r.rev == 2 {
            continue;
        }
        let (from, to) = (text.len(), text.len() + r.text.len());
        push_shown(&mut text, &r.text);
        let add = |mut a: pango::Attribute| {
            a.set_start_index(from as u32);
            a.set_end_index(to as u32);
            list.insert(a);
        };
        let size = f64::from(if r.size > 0.0 { r.size } else { look.size_pt });
        if r.font.is_some() || r.size > 0.0 || r.b || r.i {
            let d = fonts::desc(r.font.as_deref().or(Some(&look.font)), size, r.b || look.bold, r.i || look.italic);
            add(pango::AttrFontDesc::new(&d).into());
        }
        let color = if r.color != 0 { argb(r.color) } else if r.link.is_some() { LINK } else { 0 };
        let color = match (env.show_changes, r.rev) { (true, 1) => INSERTED, (true, 2) => DELETED, _ => color };
        if color != 0 {
            let (a, b, c) = rgb16(color);
            add(pango::AttrColor::new_foreground(a, b, c).into());
        }
        if r.hl != 0 {
            let (a, b, c) = rgb16(argb(r.hl));
            add(pango::AttrColor::new_background(a, b, c).into());
        }
        let under = if r.u || r.link.is_some() {
            match r.u_style { 1 => pango::Underline::DoubleLine, 3 => pango::Underline::ErrorLine, _ => pango::Underline::SingleLine }
        } else if env.show_changes && r.rev == 1 {
            pango::Underline::SingleLine
        } else {
            pango::Underline::None
        };
        if under != pango::Underline::None {
            add(pango::AttrInt::new_underline(under).into());
        }
        if (r.strike && !r.double_strike) || (env.show_changes && r.rev == 2) {
            add(pango::AttrInt::new_strikethrough(true).into());
        }
        if r.double_strike {
            doubles.push((from, to, size * if r.va != 0 { 0.6 } else { 1.0 }, if color != 0 { color } else { ink_of(look) }));
        }
        if r.va != 0 {
            let (scale, shift) = if r.va == 1 { (pango::FontScale::Superscript, pango::BaselineShift::Superscript) } else { (pango::FontScale::Subscript, pango::BaselineShift::Subscript) };
            add(pango::AttrInt::new_font_scale(scale).into());
            add(pango::AttrInt::new_baseline_shift(shift).into());
        }
        if r.caps {
            add(pango::AttrInt::new_text_transform(pango::TextTransform::Uppercase).into());
        } else if r.small_caps {
            add(pango::AttrInt::new_variant(pango::Variant::SmallCaps).into());
        }
        if r.spacing != 0.0 && r.spacing.is_finite() {
            add(pango::AttrInt::new_letter_spacing(units(f64::from(r.spacing.clamp(-50.0, 200.0)))).into());
        }
    }
    (text, list, doubles)
}

pub fn ink_of(look: &Look) -> u32 {
    if look.color != 0 { argb(look.color) } else { 0xFF00_0000 }
}

fn wrap_of(l: &pango::Layout, width: f64) {
    l.set_width(units(width.max(8.0)));
    l.set_wrap(pango::WrapMode::WordChar);
}

/// The height of a line as Word counts it (the fonts' ascent, descent and line gap, times the line spacing), and where
/// its baseline is. The extra space of a wide spacing sits over the text.
fn line_metrics(line: &pango::LayoutLine, natural: (f64, f64), spacing: f64) -> (f64, f64) {
    let (mut asc, mut desc) = natural;
    for r in line.runs() {
        let m = r.item().analysis().font().metrics(None);
        let gap = (pt(m.height()) - pt(m.ascent()) - pt(m.descent())).max(0.0);
        // The rise of superscript and subscript text is in the natural size already.
        if pt(m.ascent()) + 0.01 >= asc {
            asc = asc.max(pt(m.ascent()) + gap);
        }
        desc = desc.max(pt(m.descent()));
    }
    let h = asc + desc;
    let full = h * spacing;
    (full, asc + full - h)
}

/// Lays out one text paragraph for a column of `width`. `number` is its place in its numbered list.
pub fn paragraph(p: &Para, look: &Look, width: f64, number: i32, env: Env) -> ParaLay {
    let (text, attrs, double_strikes) = attributes(&p.runs, look, env);
    let base = fonts::desc(Some(&look.font), f64::from(look.size_pt), look.bold, look.italic);
    let layout = fonts::layout("", &base);
    layout.set_text(&text);
    layout.set_attributes(Some(&attrs));

    let indent = f64::from(p.indent.clamp(-200.0, 2000.0));
    let label_text = if lists::is_list(p) {
        if p.style == PStyle::Number { lists::number(p.level, number) } else { env.doc.looks.bullet(p.level) }
    } else {
        String::new()
    };
    let hang = if label_text.is_empty() { 0.0 } else { 18.0 + 18.0 * f64::from(p.level.clamp(0, lists::MAX)) };
    let mark = p.mark.as_ref().and_then(|m| {
        let s = pics::get(&m.bytes)?;
        let w = (f64::from(m.frac) * width).clamp(2.0, (width / 4.0).max(2.0));
        Some((pics::key(&m.bytes), s, indent + hang, w, w * f64::from(m.h.max(1)) / f64::from(m.w.max(1))))
    });
    let x = indent + hang + mark.as_ref().map_or(0.0, |m| m.3 + 2.0);
    wrap_of(&layout, width - x);
    // The first tab stops of Word: every half inch.
    let mut tabs = pango::TabArray::new(1, false);
    tabs.set_tab(0, pango::TabAlign::Left, units(36.0));
    layout.set_tabs(Some(&tabs));
    let first = f64::from(p.first_line.clamp(-500.0, 500.0));
    if first != 0.0 && label_text.is_empty() {
        layout.set_indent(units(first));
    }
    let align = if p.align == 0 && look.align > 0 { look.align } else { p.align };
    layout.set_alignment(match align { 1 => pango::Alignment::Center, 2 => pango::Alignment::Right, _ => pango::Alignment::Left });
    layout.set_justify(align == 3);
    // A Hebrew or Arabic paragraph starts at the right.
    layout.set_auto_dir(true);

    let spacing = f64::from(p.line.unwrap_or(look.line).clamp(0.5, 10.0));
    let marks: Vec<(usize, usize)> = if env.doc.footnotes.is_empty() { Vec::new() } else { note_marks(&text, env.doc.footnotes.len()) };
    let mut lines = Vec::new();
    let mut top = 0.0;
    let mut it = layout.iter();
    loop {
        let (_, log) = it.line_extents();
        let y0 = pt(log.y());
        let natural_base = pt(it.baseline()) - y0;
        if let Some(line) = it.line_readonly() {
            let (height, base) = line_metrics(&line, (natural_base, pt(log.height()) - natural_base), spacing);
            let (start, len) = (line.start_index().max(0) as usize, line.length().max(0) as usize);
            let notes = marks.iter().filter(|(at, _)| (start..start + len).contains(at)).map(|m| m.1).collect();
            lines.push(Line { line, start, len, x: pt(log.x()), width: pt(log.width()), top, height, base, notes });
            top += height;
        }
        if !it.next_line() {
            break;
        }
    }
    let label = (!label_text.is_empty()).then(|| {
        // The number looks like the first letters of its text (a bold item has a bold number).
        let r = p.runs.iter().find(|r| !r.text.trim().is_empty());
        let size = r.filter(|r| r.size > 0.0).map_or(look.size_pt, |r| r.size);
        // A bullet from a symbol font of the file is one of the common marks here, so the label uses the text's font.
        let d = fonts::desc(Some(&look.font), f64::from(size), look.bold || r.is_some_and(|r| r.b && p.style == PStyle::Number), look.italic);
        let l = fonts::layout(&label_text, &d);
        let w = fonts::size(&l).0;
        (l, indent + hang - w.max(18.0).min(hang.max(18.0)))
    });
    let drop_cap = (p.drop_cap && lines.len() > 1).then(|| text.chars().next().filter(|c| c.is_alphabetic())).flatten().map(|c| {
        let d = fonts::desc(Some(&look.font), f64::from(look.size_pt) * 3.0, look.bold, look.italic);
        let l = fonts::layout(&c.to_string(), &d);
        let (w, h) = fonts::size(&l);
        (l, w, h)
    });
    ParaLay {
        id: next_id(),
        layout,
        lines,
        x,
        label,
        before: 0.0,
        after: 0.0,
        height: top,
        text_len: text.len(),
        rule: argb(look.rule_below),
        ink: ink_of(look),
        mark,
        drop_cap,
        double_strikes,
    }
}

/// Footnote marks in a text: (byte position, note number).
pub fn note_marks(text: &str, count: usize) -> Vec<(usize, usize)> {
    use documents_core::doc::notes;
    if !text.contains(|c| notes::is_sup(c)) {
        return Vec::new();
    }
    let mut at = 0;
    let mut out = Vec::new();
    for (piece, n) in notes::split(text, count) {
        if n > 0 {
            out.push((at, n));
        }
        at += piece.len();
    }
    out
}

pub fn text_box(t: &TextBox, align: i32, look: &Look, width: f64) -> BoxLay {
    let w = (width * 0.6).max(60.0).min(width);
    let mut d = fonts::desc(Some(&look.font), f64::from(look.size_pt), false, false);
    d.set_absolute_size(f64::from(look.size_pt) * f64::from(pango::SCALE));
    let text = fonts::layout(&t.text, &d);
    text.set_alignment(pango::Alignment::Center);
    wrap_of(&text, w - 20.0);
    let h = fonts::size(&text).1 + 20.0;
    let x = match align { 0 => 0.0, 2 => width - w, _ => (width - w) / 2.0 };
    BoxLay { id: next_id(), x, w, h, shape: t.shape, fill: argb(t.fill), text }
}

pub fn picture(p: &Para, im: &documents_core::doc::Image, width: f64, page_h: f64) -> PicLay {
    let surface = pics::get(&im.bytes);
    let cut = |v: f32| f64::from(v.clamp(0.0, 0.95));
    let crop = pics::Crop { l: cut(im.crop_l), t: cut(im.crop_t), r: cut(im.crop_r), b: cut(im.crop_b) };
    let (pw, ph) = surface.as_ref().map_or((f64::from(im.w.max(1)), f64::from(im.h.max(1))), |s| (f64::from(s.width()), f64::from(s.height())));
    let mut w = width * f64::from(if im.frac > 0.0 { im.frac.min(2.0) } else { 1.0 });
    let mut h = w * (ph * (1.0 - crop.t - crop.b).max(0.01)) / (pw * (1.0 - crop.l - crop.r).max(0.01));
    if im.rotation.rem_euclid(180) == 90 {
        // The width in the file is the width before the turn.
        std::mem::swap(&mut w, &mut h);
    }
    // A picture never needs more than one page.
    let k = (page_h / h).min(1.0);
    (w, h) = (w * k, h * k);
    let x = match p.align { 1 => (width - w) / 2.0, 2 => width - w, _ => 0.0 };
    PicLay { id: next_id(), key: pics::key(&im.bytes), surface, x, w, h, crop, rotation: im.rotation }
}

/// Lays out a table for a width. `sub` lays out the paragraphs of a cell.
pub fn table(t: &Table, body: &Look, width: f64, page_h: f64, env: Env, depth: usize) -> TableLay {
    let cols = t.col_count().max(1);
    let fr = t.fractions();
    let mut xs = vec![0.0];
    for c in 0..cols {
        xs.push(xs[c] + width * f64::from(*fr.get(c).unwrap_or(&(1.0 / cols as f32))));
    }
    let pad = f64::from(t.cell_pad.clamp(0.0, 30.0));
    let n = t.rows.len();
    let mut spans = std::collections::HashMap::new();
    let mut covered = std::collections::HashSet::new();
    for &((r, c), (rs, cs)) in &t.spans {
        let (r, c) = (r as usize, c as usize);
        if r >= n || c >= cols {
            continue;
        }
        let (rs, cs) = ((rs as usize).clamp(1, n - r), (cs as usize).clamp(1, cols - c));
        spans.insert((r, c), (rs, cs));
        for a in r..r + rs {
            for b in c..c + cs {
                if (a, b) != (r, c) {
                    covered.insert((a, b));
                }
            }
        }
    }
    let shades: std::collections::HashMap<_, _> = t.shading.iter().copied().collect();
    let valigns: std::collections::HashMap<_, _> = t.v_align.iter().copied().collect();
    // Text in a cell has the body look without the space around paragraphs.
    let cell_look = Look { before: 0.0, after: 0.0, line: 1.0, ..body.clone() };
    let mut cells = Vec::new();
    for r in 0..n {
        for c in 0..cols {
            if covered.contains(&(r, c)) {
                continue;
            }
            let (rs, cs) = spans.get(&(r, c)).copied().unwrap_or((1, 1));
            let w = xs[c + cs] - xs[c];
            let paras = cell_paras(t, r, c);
            let blocks = story(&paras, Some(&cell_look), (w - 2.0 * pad).max(8.0), page_h, env, depth + 1);
            let content = blocks.last().map_or(0.0, |b| b.y + b.h);
            let key = (r as u32, c as u32);
            let notes = if env.doc.footnotes.is_empty() { Vec::new() } else { paras.iter().flat_map(|p| note_marks(&p.text(), env.doc.footnotes.len())).map(|m| m.1).collect() };
            cells.push(CellLay { r, c, rs, cs, x: xs[c], w, blocks, content, shade: argb(*shades.get(&key).unwrap_or(&0)), valign: *valigns.get(&key).unwrap_or(&0), notes });
        }
    }
    let mut hs = vec![0.0f64; n];
    for k in cells.iter().filter(|k| k.rs == 1) {
        hs[k.r] = hs[k.r].max(k.content + pad);
    }
    for h in &mut hs {
        *h = h.max(4.0);
    }
    for k in cells.iter().filter(|k| k.rs > 1) {
        let have: f64 = hs[k.r..k.r + k.rs].iter().sum();
        hs[k.r + k.rs - 1] += (k.content + pad - have).max(0.0);
    }
    let mut ys = vec![0.0];
    for h in hs {
        ys.push(ys[ys.len() - 1] + h);
    }
    TableLay { id: next_id(), xs, ys, cells, pad, borders: t.borders, border_style: t.border_style, lines: t.lines.clone(), repeat_header: t.repeat_header }
}

/// The paragraphs of a table cell: the formatted ones of the file, or plain ones made from the cell's text.
pub fn cell_paras(t: &Table, r: usize, c: usize) -> Vec<Para> {
    if let Some(ps) = t.rich_at(r, c).filter(|ps| !ps.is_empty()) {
        return ps.clone();
    }
    let s = t.rows.get(r).and_then(|row| row.get(c)).map_or("", String::as_str);
    s.split('\n').map(|l| Para::text_para(PStyle::Body, l)).collect()
}

/// The space over and under a paragraph, with the rule of styles that leave it out between two of their own.
pub fn spaces(ps: &[Para], i: usize, look: &Look) -> (f64, f64) {
    let p = &ps[i];
    let same = |o: Option<&Para>| o.is_some_and(|o| !o.is_block() && o.style == p.style && o.style_id == p.style_id);
    let before = if look.contextual && i > 0 && same(ps.get(i - 1)) { 0.0 } else { p.before.unwrap_or(look.before) };
    let after = if look.contextual && same(ps.get(i + 1)) { 0.0 } else { p.after.unwrap_or(look.after) };
    (f64::from(before.clamp(0.0, 1600.0)), f64::from(after.clamp(0.0, 1600.0)))
}

/// Paragraphs under each other in a cell. `plain` is the look of paragraphs that have the body style there.
pub fn story(ps: &[Para], plain: Option<&Look>, width: f64, page_h: f64, env: Env, depth: usize) -> Vec<Block> {
    let numbers = lists::numbers(ps);
    let mut y = 0.0;
    let mut out = Vec::new();
    for (i, p) in ps.iter().enumerate() {
        let look = match plain {
            Some(l) if p.style == PStyle::Body && p.style_id.is_none() => l.clone(),
            Some(l) => {
                let own = env.doc.looks.of(p);
                // The styles of cell text give the font; its space comes only from the paragraph itself.
                Look { before: l.before, after: l.after, line: own.line.min(1.15), ..own }
            }
            None => env.doc.looks.of(p),
        };
        let kind = if let Some(im) = &p.image {
            BlockKind::Picture(Rc::new(picture(p, im, width, page_h)))
        } else if let Some(t) = p.table.as_ref().filter(|_| depth < 6) {
            BlockKind::Table(Rc::new(table(t, &look, width, page_h, env, depth)))
        } else if let Some(t) = &p.text_box {
            BlockKind::Box(Rc::new(text_box(t, p.align, &look, width)))
        } else {
            BlockKind::Text(Rc::new(paragraph(p, &look, width, numbers[i], env)))
        };
        let (before, after) = spaces(ps, i, &look);
        if i > 0 {
            y += before;
        }
        let h = kind.height();
        out.push(Block { para: i, y, h, kind });
        y += h + if i + 1 < ps.len() { after } else { 0.0 };
    }
    out
}

impl BlockKind {
    pub fn height(&self) -> f64 {
        match self {
            BlockKind::Text(p) => p.height,
            BlockKind::Table(t) => t.height(),
            BlockKind::Picture(p) => p.h,
            BlockKind::Box(b) => b.h,
        }
    }
}

// ------------------------------------------------------------------ keys for the layout cache

fn hash_f(h: &mut impl Hasher, v: f32) {
    v.to_bits().hash(h);
}

pub fn hash_look(h: &mut impl Hasher, l: &Look) {
    l.font.hash(h);
    [l.size_pt, l.line, l.before, l.after].iter().for_each(|v| hash_f(h, *v));
    (l.color, l.bold, l.italic, l.align, l.rule_below).hash(h);
}

fn hash_runs(h: &mut impl Hasher, runs: &[Run]) {
    runs.len().hash(h);
    for r in runs {
        r.text.hash(h);
        (r.b, r.i, r.u, r.color, r.strike, r.hl, r.va, r.rev, r.u_style, r.small_caps, r.double_strike, r.caps).hash(h);
        (&r.font, r.link.is_some()).hash(h);
        hash_f(h, r.size);
        hash_f(h, r.spacing);
    }
}

fn hash_image(h: &mut impl Hasher, im: &documents_core::doc::Image) {
    (pics::key(&im.bytes), im.w, im.h, im.rotation).hash(h);
    [im.frac, im.crop_l, im.crop_t, im.crop_r, im.crop_b].iter().for_each(|v| hash_f(h, *v));
}

/// Everything of a paragraph that changes how it is laid out.
pub fn hash_para(h: &mut impl Hasher, p: &Para) {
    (p.style.index(), &p.style_id, p.align, p.level, p.drop_cap).hash(h);
    hash_runs(h, &p.runs);
    [p.indent, p.first_line, p.line.unwrap_or(-1.0), p.before.unwrap_or(-1.0), p.after.unwrap_or(-1.0)].iter().for_each(|v| hash_f(h, *v));
    if let Some(m) = &p.mark {
        hash_image(h, m);
    }
    if let Some(m) = &p.image {
        1u8.hash(h);
        hash_image(h, m);
    }
    if let Some(b) = &p.text_box {
        (2u8, &b.text, b.shape, b.fill).hash(h);
    }
    if let Some(t) = &p.table {
        (3u8, &t.rows, t.borders, t.border_style, t.repeat_header, &t.spans, &t.shading, &t.v_align).hash(h);
        t.widths.iter().for_each(|v| hash_f(h, *v));
        hash_f(h, t.cell_pad);
        t.lines.iter().for_each(|e| {
            hash_f(h, e.width);
            e.color.hash(h);
        });
        for (k, ps) in &t.rich {
            k.hash(h);
            ps.iter().for_each(|p| hash_para(h, p));
        }
    }
}
