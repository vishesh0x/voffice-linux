//! Paragraphs, tables, pictures and text boxes laid out for a width. Nothing here knows about pages.

use super::art::{self, Area, ArtLay, FloatLay, Zone};
use crate::fonts::{self, pt, units};
use crate::pics;
use pango::prelude::FontExt;
use documents_core::edit::place::{cell_paras, note_marks, spaces};
use documents_core::doc::geo::{self, LineRule, Place, Rule, StopKind, BOTTOM, LEFT, RIGHT, TOP};
use documents_core::doc::{lists, Doc, Edge, Look, Looks, PStyle, PageSetup, Para, Run, Table, TextBox};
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
    /// Where the layout of the line starts in the text of the paragraph (text beside a picture has more than one layout).
    pub from: usize,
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

impl Line {
    /// The place of a byte of the paragraph, from the left of the line.
    pub fn x_of(&self, at: usize) -> f64 {
        pt(self.line.index_to_x(at.saturating_sub(self.from) as i32, false))
    }

    /// The byte of the paragraph at a place, and how many letters more its nearest edge is.
    pub fn at_x(&self, x: f64) -> (usize, usize) {
        let hit = self.line.x_to_index(units(x));
        (hit.index().max(0) as usize + self.from, hit.trailing().max(0) as usize)
    }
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
    /// How far the empty space under a line may go into the bottom margin, so that rounding does not move a line to the next page.
    pub slack: f64,
    /// The lines and the colour around the paragraph.
    pub frame: Option<Frame>,
    /// Room over the first line and under the last one for those lines.
    pub over: f64,
    pub under: f64,
    /// What fills the space of a tab: line, from, to, character.
    pub leads: Vec<(usize, f64, f64, char)>,
    /// The objects in the text: line, from the left of the line, the object.
    pub pics: Vec<(usize, f64, Rc<ArtLay>)>,
    /// The objects on the page that belong to the paragraph.
    pub floats: Vec<Rc<FloatLay>>,
}

impl ParaLay {
    /// The height of some of its lines, with the room between them.
    pub fn span(&self, first: usize, end: usize) -> f64 {
        match (self.lines.get(first), end.checked_sub(1).and_then(|e| self.lines.get(e))) {
            (Some(a), Some(b)) if end > first => b.top + b.height - a.top,
            _ => 0.0,
        }
    }

    /// The empty room over a line (an object that no text stands beside).
    pub fn gap(&self, k: usize) -> f64 {
        let end = k.checked_sub(1).map_or(0.0, |j| self.lines[j].top + self.lines[j].height);
        (self.lines[k].top - end).max(0.0)
    }
}

/// The box around a paragraph, with distances from the left edge of the column.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    pub x0: f64,
    pub x1: f64,
    pub rules: [Rule; 4],
    pub shade: u32,
    /// How far the box goes on to the next paragraph with the same box.
    pub gap: f64,
}

/// Whether the box of a paragraph goes on in the one before and the one after it, and the space to the next.
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Joined {
    pub before: bool,
    pub after: Option<f64>,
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
    /// Room in the cell: top, left, bottom, right.
    pub pads: [f64; 4],
    /// The cell's own lines, where the file gives them.
    pub edges: Option<[Option<Edge>; 4]>,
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
    /// The least of each row that has to fit on a page before the rest goes to the next (None: the row stays whole).
    pub first_part: Vec<Option<f64>>,
    pub borders: bool,
    pub border_style: i32,
    pub lines: Vec<Edge>,
    pub repeat_header: bool,
}

impl TableLay {
    /// The left edge, and the width. The first column of a table that goes from right to left is at its right.
    pub fn left(&self) -> f64 {
        self.xs[0].min(*self.xs.last().unwrap_or(&0.0))
    }
    pub fn width(&self) -> f64 {
        (self.xs.last().unwrap_or(&0.0) - self.xs[0]).abs()
    }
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
        let room = self.ys[(k.r + k.rs).min(self.rows())] - self.ys[k.r] - k.content - k.pads[TOP] - k.pads[BOTTOM];
        k.pads[TOP] + room.max(0.0) * match k.valign { 1 => 0.5, 2 => 1.0, _ => 0.0 }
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
    /// From the left edge of the story: 0 but for a paragraph in a frame.
    pub x: f64,
    pub y: f64,
    pub h: f64,
    /// The space under it.
    pub after: f64,
    pub kind: BlockKind,
}

/// What a layout needs to know besides the paragraph itself.
#[derive(Clone, Copy)]
pub struct Env<'a> {
    pub doc: &'a Doc,
    /// Tracked changes are shown with colours; without this the text looks as if all changes were accepted.
    pub show_changes: bool,
    /// Hidden text of the file shows, with a dotted line under it. Without this it takes no place.
    pub show_hidden: bool,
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
    let complex = look.geo.as_ref().is_some_and(|g| g.complex.is_some()).then(|| look.complex());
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
        if r.hidden && !env.show_hidden && to > from {
            // Each letter has no width and no ink, and keeps its place in the text.
            let none = pango::Rectangle::new(0, 0, 0, 0);
            add(pango::AttrShape::new(&none, &none).into());
            continue;
        }
        let parts = if complex.is_some() { geo::scripts(&r.text) } else { Vec::new() };
        let size = f64::from(if r.size > 0.0 { r.size } else { look.size_pt });
        let (bold, italic) = (r.bold(look), r.italic(look));
        if parts.iter().all(|p| p.1) && !parts.is_empty() {
            // All of it has the look of its script.
        } else if r.font.is_some() || r.size > 0.0 || bold != look.bold || italic != look.italic {
            let d = fonts::desc(r.font.as_deref().or(Some(&look.font)), size, bold, italic);
            add(pango::AttrFontDesc::new(&d).into());
        }
        for (at, _) in parts.iter().filter(|p| p.1) {
            let c = complex.as_deref().unwrap_or(look);
            let size = f64::from(if r.size > 0.0 { r.size } else { c.size_pt });
            let mut a: pango::Attribute = pango::AttrFontDesc::new(&fonts::desc(r.font.as_deref().or(Some(&c.font)), size, r.bold(c), r.italic(c))).into();
            a.set_start_index((from + at.start) as u32);
            a.set_end_index((from + at.end) as u32);
            list.insert(a);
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
        } else if r.hidden {
            pango::Underline::ErrorLine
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
/// its baseline is. `pic` is the height of the tallest picture in it.
fn line_metrics(line: &pango::LayoutLine, natural: (f64, f64), spacing: f64, rule: Option<LineRule>, pic: f64, least: f64) -> (f64, f64) {
    let (mut asc, mut desc) = if pic > 0.0 { (0.0, 0.0) } else { natural };
    for r in line.runs() {
        let m = r.item().analysis().font().metrics(None);
        let gap = (pt(m.height()) - pt(m.ascent()) - pt(m.descent())).max(0.0);
        // The rise of superscript and subscript text is in the natural size already.
        if pt(m.ascent()) + 0.01 >= asc {
            asc = asc.max(pt(m.ascent()) + gap);
        }
        desc = desc.max(pt(m.descent()));
    }
    // The space that is missing to the least height goes under the text.
    let h = (asc + desc).max(least);
    let desc = h - asc;
    match rule {
        // Four fifths of an exact height are over the baseline, as in other programs.
        Some(LineRule::Exact(v)) => (f64::from(v), f64::from(v) * 0.8),
        Some(LineRule::AtLeast(v)) => {
            let h = asc.max(pic) + desc;
            let full = h.max(f64::from(v));
            (full, full - desc)
        }
        None => {
            // A picture does not grow with the line spacing.
            let full = (h * spacing).max(pic + desc);
            // The extra space of a wide spacing goes under the text; a narrow one takes room over it.
            let over = asc.max(pic);
            (full, if full < over + desc { full - desc } else { over })
        }
    }
}

/// The height of a line of one font.
fn font_height(d: &pango::FontDescription) -> f64 {
    let l = fonts::layout(" ", d);
    let h = fonts::size(&l).1;
    l.line_readonly(0).map_or(h, |line| line_metrics(&line, (0.0, 0.0), 1.0, None, 0.0, 0.0).0)
}

/// The stops of Word where a paragraph has none of its own: every half inch.
const TAB: f64 = 36.0;

fn grid(doc: &Doc) -> f64 {
    if doc.looks.tab > 0.0 { f64::from(doc.looks.tab) } else { TAB }
}

/// The first stop after `x` (from the edge of the column), with its kind.
fn next_stop(pl: &Place, x: f64, hang: Option<f64>, tab: f64) -> (f64, StopKind, Option<char>) {
    let own = pl.stops.iter().find(|s| f64::from(s.at) > x + 0.3);
    let hang = hang.filter(|h| *h > x + 0.3 && own.is_none_or(|s| f64::from(s.at) > *h));
    if let Some(h) = hang {
        return (h, StopKind::Left, None);
    }
    own.map_or_else(|| (((x + 0.3) / tab).floor() * tab + tab, StopKind::Left, None), |s| (f64::from(s.at), s.kind, s.lead))
}

/// Tab stops for a layout whose text starts at `from`.
fn tab_array(pl: &Place, from: f64, hang: Option<f64>, width: f64, tab: f64) -> pango::TabArray {
    let mut at = Vec::new();
    let mut x = from;
    while at.len() < 60 && x < width {
        let (p, kind, _) = next_stop(pl, x, hang, tab);
        at.push((p, kind));
        x = p;
    }
    let mut tabs = pango::TabArray::new(at.len().max(1) as i32, false);
    if at.is_empty() {
        tabs.set_tab(0, pango::TabAlign::Left, units(tab));
    }
    for (i, (p, kind)) in at.iter().enumerate() {
        let align = match kind { StopKind::Centre => pango::TabAlign::Center, StopKind::Right => pango::TabAlign::Right, StopKind::Decimal => pango::TabAlign::Decimal, _ => pango::TabAlign::Left };
        // A right stop on the margin stays inside, or its text would go to the next line.
        let p = if *kind == StopKind::Right { p.min(width - 0.05) } else { *p };
        tabs.set_tab(i as i32, align, units(p - from));
        if *kind == StopKind::Decimal {
            tabs.set_decimal_point(i as i32, '.');
        }
    }
    tabs
}

/// The first tab of a layout that starts after the end of its line, where the paragraph has no stop of its own so far out.
/// `from`: the byte of the text where the layout starts, `x`: its left edge.
fn tab_outside(layout: &pango::Layout, from: usize, x: f64, end: f64, pl: &Place) -> Option<usize> {
    let text = layout.text();
    if !text.contains("\t\t") {
        return None;
    }
    let mut it = layout.iter();
    loop {
        if let Some(line) = it.line_readonly() {
            let (a, n) = (line.start_index().max(0) as usize, line.length().max(0) as usize);
            let dx = x + pt(it.line_extents().1.x());
            for (i, _) in text.get(a..a + n)?.match_indices('\t').skip(1) {
                let at = dx + pt(line.index_to_x((a + i) as i32, false));
                if at >= end - 0.5 && pl.stops.iter().all(|s| f64::from(s.at) <= at + 0.3) {
                    return Some(from + a + i);
                }
            }
        }
        if !it.next_line() {
            return None;
        }
    }
}

/// Lays out one text paragraph for a column of `width`. `label_text` is its number or bullet. `zones` are the objects that its
/// text goes around, from the left of the column and the top of its first line.
pub fn paragraph(p: &Para, look: &Look, width: f64, label_text: &str, joined: Joined, env: Env, zones: &[Zone], depth: usize) -> ParaLay {
    let (text, attrs, double_strikes) = attributes(&p.runs, look, env);
    let pl = geo::place(p, look);
    let tab = grid(env.doc);
    let own = p.geo.as_deref();
    let end_size = own.map_or(0.0, |g| g.end_size);
    let size = if text.is_empty() && end_size > 0.0 { end_size } else { look.size_pt };
    let base = fonts::desc(Some(&look.font), f64::from(size), look.bold, look.italic);
    // Room for the objects in the text.
    let mut inline = Vec::new();
    let mut at = 0;
    for r in p.runs.iter().filter(|r| env.show_changes || r.rev != 2) {
        let lay = match (&r.art, &r.object) {
            (Some(i), _) => Some(ArtLay::of_line(i, env, depth)),
            (None, Some(o)) => Some(ArtLay::of_object(o, f64::from(look.size_pt), width)),
            // An equation is a picture over its plain text, as long as nobody changed that text.
            _ if r.math.as_ref().is_some_and(|m| m.text == r.text) && !r.text.is_empty() => {
                let color = match (env.show_changes, r.rev) { (true, 1) => INSERTED, (true, 2) => DELETED, _ if r.color != 0 => argb(r.color), _ => ink_of(look) };
                r.math.as_ref().and_then(|m| ArtLay::of_math(m, f64::from(if r.size > 0.0 { r.size } else { look.size_pt }), color))
            }
            _ => None,
        };
        if let Some(lay) = lay.filter(|_| !r.hidden || env.show_hidden) {
            let lay = Rc::new(lay);
            let b = pango::Rectangle::new(0, units(lay.low - lay.h), units(lay.w), units(lay.h));
            let mut a = pango::AttrShape::new(&b, &b);
            let first = r.text.chars().next().map_or(0, char::len_utf8);
            a.set_start_index(at as u32);
            a.set_end_index((at + first) as u32);
            attrs.insert(a);
            if first < r.text.len() {
                // The first letter has the room, and the other ones have none and stay with it.
                let none = pango::Rectangle::new(0, 0, 0, 0);
                let mut a = pango::AttrShape::new(&none, &none);
                a.set_start_index((at + first) as u32);
                a.set_end_index((at + r.text.len()) as u32);
                attrs.insert(a);
                let mut a = pango::AttrInt::new_allow_breaks(false);
                a.set_start_index(at as u32);
                a.set_end_index((at + r.text.len()) as u32);
                attrs.insert(a);
            }
            inline.push((at, lay));
        }
        at += r.text.len();
    }
    let floats: Vec<Rc<FloatLay>> = p.floats().iter().map(|f| Rc::new(FloatLay::new(f, env, depth))).collect();

    if look.geo.as_ref().and_then(|g| g.kern) == Some(false) {
        attrs.insert(pango::AttrFontFeatures::new("kern=0"));
    }
    let (left, first) = (f64::from(pl.left), f64::from(pl.first));
    let right = f64::from(pl.right);
    // A Hebrew or Arabic paragraph is laid out from its right side: `x` counts from there until the end of this function.
    let rtl = geo::from_right(p, look, env.doc.looks.told_sides);
    // The number or bullet, and where the text goes after it: first line, other lines.
    let label_of = |fonts_like: bool| {
        // The number looks like the first letters of its text (a bold item has a bold number).
        let r = p.runs.iter().find(|r| !r.text.trim().is_empty());
        let level = pl.level.as_ref();
        let bold = level.and_then(|l| l.bold).unwrap_or(r.map_or(look.bold, |r| if fonts_like || p.style == PStyle::Number { r.bold(look) } else { look.bold }));
        let font = level.map(|l| l.font.as_str()).filter(|f| !f.is_empty()).or(r.and_then(|r| r.font.as_deref()).filter(|_| level.is_some())).unwrap_or(&look.font);
        let size = level.map_or(0.0, |l| l.size).max(0.0);
        let size = if size > 0.0 { size } else { r.filter(|r| r.size > 0.0).map_or(look.size_pt, |r| r.size) }.max(1.0);
        // A bullet from a symbol font of the file is one of the common marks here, so the label uses the text's font.
        let d = fonts::desc(Some(font), f64::from(size), bold, level.and_then(|l| l.italic).unwrap_or(look.italic));
        let l = fonts::layout(label_text, &d);
        if let Some(c) = level.map(|l| l.color).filter(|c| *c != 0) {
            let list = fonts::no_hyphens();
            let (r, g, b) = rgb16(argb(c));
            list.insert(pango::AttrColor::new_foreground(r, g, b));
            l.set_attributes(Some(&list));
        }
        let w = fonts::size(&l).0;
        (l, w)
    };
    let mut label = None;
    let (start, rest) = if label_text.is_empty() {
        // A level without a mark (outline text) still has its indents.
        (left + first, left)
    } else if let Some(level) = &pl.level {
        let (l, w) = label_of(true);
        let x = left + first - match level.align { 1 => w / 2.0, 2 => w, _ => 0.0 };
        let end = x + w;
        label = Some((l, x));
        let text_at = match level.after {
            0 => next_stop(&pl, end - 0.3, (first < 0.0).then_some(left), tab).0,
            1 => end + fonts::size(&fonts::layout(" ", &base)).0.max(f64::from(look.size_pt) * 0.25),
            _ => end,
        };
        let text_at = text_at.max(end + f64::from(level.gap));
        (text_at, left)
    } else {
        // The place that Word gives to its own lists, so that a save changes nothing.
        let hang = left + 36.0 + 18.0 * f64::from(p.level.clamp(0, lists::MAX));
        let (l, w) = label_of(false);
        label = Some((l, hang - w.max(18.0).min(hang.max(18.0))));
        (hang, hang)
    };
    let mark = p.mark.as_ref().and_then(|m| {
        let s = pics::get(&m.bytes)?;
        let w = (f64::from(m.frac) * width).clamp(2.0, (width / 4.0).max(2.0));
        Some((pics::key(&m.bytes), s, start, w, w * f64::from(m.h.max(1)) / f64::from(m.w.max(1))))
    });
    let start = start + mark.as_ref().map_or(0.0, |m| m.3);
    // The layout starts at the left of its lines; the indent of Pango moves the first line, or all others.
    let x = start.min(rest);
    let end = (width - right).max(x + 8.0);
    // An equation in a paragraph of its own stands in the middle, as in Word.
    let alone = || p.runs.iter().all(|r| r.math.as_ref().is_some_and(|m| m.xml.contains("oMathPara")) || r.text.trim().is_empty());
    let align = if p.align == 0 && p.runs.iter().any(|r| r.math.is_some()) && alone() { 1 } else { p.align };
    // A layout of a part of the text (bytes), between x and `end`.
    let make = |part: std::ops::Range<usize>, x: f64, end: f64, indent: f64, tabs: pango::TabArray| {
        let from = part.start;
        let layout = if rtl { fonts::layout_rtl(&base) } else { fonts::layout("", &base) };
        layout.set_text(&text[part]);
        if from == 0 {
            layout.set_attributes(Some(&attrs));
        } else {
            layout.set_attributes(Some(&later(&attrs, from as u32)));
        }
        wrap_of(&layout, end - x);
        layout.set_tabs(Some(&tabs));
        if indent != 0.0 {
            layout.set_indent(units(indent));
        }
        // Without the automatic direction, left and right of Pango are the real sides.
        layout.set_alignment(match align { 1 => pango::Alignment::Center, a if (a == 2) != rtl => pango::Alignment::Right, _ => pango::Alignment::Left });
        layout.set_justify(align == 3);
        layout.set_auto_dir(false);
        layout
    };
    let hang = (rest > start || label.is_some()).then_some(rest);
    let layout = make(0..text.len(), x, end, start - rest, tab_array(&pl, start, hang, end, tab));
    let spacing = f64::from(pl.spacing.clamp(0.5, 10.0));
    let marks: Vec<(usize, usize)> = if env.doc.footnotes.is_empty() { Vec::new() } else { note_marks(&text, env.doc.footnotes.len()) };
    let mut lines: Vec<Line> = Vec::new();
    let mut top = 0.0;
    let mut leads = Vec::new();
    let mut shown = Vec::new();
    // Takes the lines of a layout that starts at byte `from` and at `dx` from the left of the paragraph, while `ok` says yes to
    // the height of a line. Gives the byte of the first line that was not taken.
    let mut take = |layout: &pango::Layout, dx: f64, from: usize, range: std::ops::RangeInclusive<usize>, top: &mut f64, ok: &mut dyn FnMut(f64, f64) -> bool| -> Option<usize> {
        let mut it = layout.iter();
        loop {
            let (_, log) = it.line_extents();
            let y0 = pt(log.y());
            let natural_base = pt(it.baseline()) - y0;
            if let Some(line) = it.line_readonly().filter(|l| range.contains(&(l.start_index().max(0) as usize + from))) {
                let (start, len) = (line.start_index().max(0) as usize + from, line.length().max(0) as usize);
                let at = |i: usize| pt(line.index_to_x((i - from) as i32, false));
                let here = || inline.iter().filter(|q| (start..start + len).contains(&q.0));
                let pic = here().map(|q| q.1.h).fold(0.0, f64::max);
                // A picture in the line counts as a letter of its font: the line is at least as high as one of the paragraph's own text.
                let least = if pic > 0.0 || (start == 0 && mark.is_some()) { font_height(&base) } else { 0.0 };
                let (height, base) = line_metrics(&line, (natural_base, pt(log.height()) - natural_base), spacing, pl.line, pic, least);
                if !ok(*top, height) {
                    return Some(start);
                }
                shown.extend(here().map(|(i, lay)| (lines.len(), at(*i), lay.clone())));
                let notes = marks.iter().filter(|(at, _)| (start..start + len).contains(at)).map(|m| m.1).collect();
                let lx = dx + pt(log.x());
                if pl.stops.iter().any(|s| s.lead.is_some()) {
                    for (i, _) in text[start..start + len].match_indices('\t') {
                        let (a, b) = (at(start + i), at(start + i + 1));
                        let from_start = if rtl { end - lx - a } else { x + lx + a };
                        if let (_, _, Some(c)) = next_stop(&pl, from_start, hang, tab) {
                            leads.push((lines.len(), a, b, c));
                        }
                    }
                }
                lines.push(Line { line, from, start, len, x: lx, width: pt(log.width()), top: *top, height, base, notes });
                *top += height;
            }
            if !it.next_line() {
                return None;
            }
        }
    };
    let break_at = text.find('\n').unwrap_or(text.len());
    let mut any = |_: f64, _: f64| true;
    let mut label = label;
    // The objects as seen from the side where the lines start.
    let seen: Vec<Zone> = zones.iter().map(|z| if rtl { Zone { x0: width - z.x1, x1: width - z.x0, ..*z } } else { *z }).collect();
    let zones = &seen[..];
    // How far a layout between two places is from the left of the first one.
    let shift = |from: f64, to: f64| if rtl { end - to } else { from - x };
    if !zones.is_empty() {
        // Beside objects each group of lines with the same room has a layout of its own.
        let tall = font_height(&base) * spacing;
        let (mut from, mut guess) = (0, tall);
        for turn in 0..10_000 {
            let (l, r) = match art::free(zones, top, guess, (x, end)) {
                Ok(v) => v,
                Err(y) => {
                    top = y.max(top + 0.5);
                    guess = tall;
                    continue;
                }
            };
            let opens = from == 0;
            let lead_in = if opens { start.max(l + (start - rest).max(0.0)) } else { rest.max(l) };
            let others = rest.max(l);
            if let (true, Some(at)) = (opens && lead_in > start, label.as_mut()) {
                at.1 += lead_in - start;
            }
            let left = lead_in.min(others);
            let part = make(from..text.len(), left, r, lead_in - others, tab_array(&pl, lead_in, hang.filter(|_| opens), r, tab));
            let had = top;
            // Pango takes the lines after a line break as first lines, so a layout with another first line ends there.
            let last = if opens && (lead_in - others).abs() > 0.01 { break_at } else { usize::MAX };
            let mut first_h = 0.0;
            let next = take(&part, shift(left, r), from, from..=last, &mut top, &mut |y, h| {
                if first_h == 0.0 {
                    first_h = h;
                }
                turn > 9_000 || art::free(zones, y, h, (x, end)) == Ok((l, r))
            });
            match next {
                // Not even one line fits in this room: look for the room of a line of its height.
                Some(_) if top == had => guess = first_h,
                Some(n) => (from, guess) = (n, tall),
                None if last < text.len() => (from, guess) = (last + 1, tall),
                None => break,
            }
        }
    } else if let Some(cut) = tab_outside(&layout, 0, x, end, &pl).filter(|_| !rtl) {
        // Pango never starts a line with a tab, so tabs that come after the end of the line would leave the page.
        let (mut from, mut to, mut turns) = (0, cut, 0);
        loop {
            let opens = from == 0;
            let (at, indent, room) = if opens { (x, start - rest, (start, hang)) } else { (rest, 0.0, (rest, None)) };
            let part = make(from..to, at, end, indent, tab_array(&pl, room.0, room.1, end, tab));
            take(&part, at - x, from, 0..=usize::MAX, &mut top, &mut any);
            if to >= text.len() {
                break;
            }
            from = to;
            turns += 1;
            let ahead = make(from..text.len(), rest, end, 0.0, tab_array(&pl, rest, None, end, tab));
            to = tab_outside(&ahead, from, rest, end, &pl).filter(|n| *n > from && turns < 500).unwrap_or(text.len());
        }
    } else if (start - rest).abs() > 0.01 && text.contains('\n') {
        // Pango takes the lines after a line break as first lines. Where the first line has another place, they come from a
        // second layout.
        let second = make(break_at + 1..text.len(), rest, end, 0.0, tab_array(&pl, rest, None, end, tab));
        take(&layout, 0.0, 0, 0..=break_at, &mut top, &mut any);
        take(&second, shift(rest, end), break_at + 1, 0..=usize::MAX, &mut top, &mut any);
    } else {
        take(&layout, 0.0, 0, 0..=usize::MAX, &mut top, &mut any);
    }
    let drop_cap = (p.drop_cap && lines.len() > 1).then(|| text.chars().next().filter(|c| c.is_alphabetic())).flatten().map(|c| {
        let d = fonts::desc(Some(&look.font), f64::from(look.size_pt) * 3.0, look.bold, look.italic);
        let l = fonts::layout(&c.to_string(), &d);
        let (w, h) = fonts::size(&l);
        (l, w, h)
    });
    // The lines around the paragraph. Two paragraphs with the same box share one.
    let ruled = has_box(&pl);
    let mut rules = pl.rules;
    if joined.before {
        rules[TOP].width = 0.0;
    }
    if joined.after.is_some() {
        rules[BOTTOM].width = 0.0;
    }
    let room = |r: &Rule| if r.width > 0.0 { f64::from(r.width + r.space) } else { 0.0 };
    let side = |r: &Rule| if r.width > 0.0 { f64::from(r.space) + f64::from(r.width) / 2.0 } else { 0.0 };
    let frame = ruled.then(|| Frame {
        x0: if rtl { right } else { left.min(left + first) } - side(&rules[LEFT]),
        x1: width - if rtl { left.min(left + first) } else { right } + side(&rules[RIGHT]),
        rules,
        shade: argb(pl.shade),
        gap: joined.after.unwrap_or(0.0),
    });
    if let (Some((l, at)), true) = (label.as_mut(), rtl) {
        *at = width - *at - fonts::size(l).0;
    }
    ParaLay {
        id: next_id(),
        layout,
        lines,
        x: if rtl { width - end } else { x },
        label,
        before: 0.0,
        after: 0.0,
        height: top,
        text_len: text.len(),
        rule: if ruled { 0 } else { argb(look.rule_below) },
        ink: ink_of(look),
        mark,
        drop_cap,
        double_strikes,
        slack: if pl.line.is_none() { (spacing - 1.0).clamp(0.0, 0.1) * 10.0 } else { 0.0 },
        over: if ruled { room(&rules[TOP]) } else { 0.0 },
        under: if ruled { room(&rules[BOTTOM]) } else { 0.0 },
        frame,
        leads,
        pics: shown,
        floats,
    }
}

/// The attributes for the text from a byte on.
fn later(list: &pango::AttrList, from: u32) -> pango::AttrList {
    let out = pango::AttrList::new();
    for mut a in list.attributes() {
        if a.end_index() <= from {
            continue;
        }
        a.set_start_index(a.start_index().saturating_sub(from));
        if a.end_index() != u32::MAX {
            a.set_end_index(a.end_index() - from);
        }
        out.insert(a);
    }
    out
}

fn has_box(p: &Place) -> bool {
    p.shade != 0 || p.rules.iter().any(|r| r.width > 0.0)
}

/// Whether a line or a colour around the paragraph is said anywhere (quick, for most paragraphs have none).
pub fn may_have_box(p: &Para, look: &Look) -> bool {
    p.geo.iter().chain(&look.geo).any(|g| g.shade.is_some() || g.rules.iter().any(Option::is_some))
}

/// Whether paragraph `i` shares its box with its neighbours.
pub fn joined(ps: &[Para], i: usize, looks: &Looks) -> Joined {
    let place = |p: &Para| -> Option<(Place, Look)> {
        if p.is_block() {
            return None;
        }
        let l = looks.of(p);
        if l.geo.is_none() && p.geo.is_none() {
            return None;
        }
        Some((geo::place(p, &l), l)).filter(|(p, _)| has_box(p))
    };
    let Some((own, l)) = ps.get(i).and_then(place) else { return Joined::default() };
    let same = |o: &Option<(Place, Look)>| {
        o.as_ref().is_some_and(|(o, _)| o.rules == own.rules && o.shade == own.shade && o.left.min(o.left + o.first) == own.left.min(own.left + own.first) && o.right == own.right)
    };
    let next = ps.get(i + 1).and_then(place);
    Joined {
        before: i > 0 && same(&place(&ps[i - 1])),
        after: if same(&next) { next.map(|(_, nl)| spaces(ps, i, &l, looks).1 + spaces(ps, i + 1, &nl, looks).0) } else { None },
    }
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

/// The height of what may not stand alone at the end of a page: the first line, or two where a paragraph has just two or three.
fn first_lines(b: &Block) -> f64 {
    b.y + match &b.kind {
        BlockKind::Text(p) => p.lines.iter().take(if p.lines.len() < 2 { 1 } else { 2 }).map(|l| l.height).sum(),
        _ => b.h,
    }
}

/// Lays out a table for a width. `sub` lays out the paragraphs of a cell.
pub fn table(t: &Table, body: &Look, width: f64, page_h: f64, env: Env, depth: usize) -> TableLay {
    let cols = t.col_count().max(1);
    let fr = t.fractions();
    let place = t.place.as_deref();
    // A table of a file has its own width and place; one of the app is as wide as the text.
    let full = place.map(|p| f64::from(p.width)).filter(|w| *w > 0.0).unwrap_or(width);
    let x0 = place.map_or(0.0, |p| match p.align { 1 => (width - full) / 2.0, 2 if p.rtl => 0.0, 2 => width - full, _ => f64::from(p.x) });
    let rtl = place.is_some_and(|p| p.rtl);
    let (x0, full_in) = if rtl { (if place.is_some_and(|p| p.align == 0) { width - x0 } else { x0 + full }, -full) } else { (x0, full) };
    let mut xs = vec![x0];
    for c in 0..cols {
        xs.push(xs[c] + full_in * f64::from(*fr.get(c).unwrap_or(&(1.0 / cols as f32))));
    }
    let pad = f64::from(t.cell_pad.clamp(0.0, 30.0));
    let pads_at = |r: usize, c: usize| match place {
        Some(p) => p.pads_at(r, c).map(|v| f64::from(v.clamp(0.0, 200.0))),
        None => [pad / 2.0, pad, pad / 2.0, pad],
    };
    let edges: std::collections::HashMap<_, _> = place.map_or(&[][..], |p| &p.edges).iter().copied().collect();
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
            let w = (xs[c + cs] - xs[c]).abs();
            let paras = cell_paras(t, r, c);
            let mut pads = pads_at(r, c);
            if place.is_some() {
                // The lines take room too: the one over the cell, the last one under the table, half of the one at the left.
                let own = edges.get(&(r as u32, c as u32));
                let line = |side: usize, i: usize| {
                    let e = own.and_then(|e: &[Option<Edge>; 4]| e[side]).or_else(|| t.lines.get(i).copied().filter(|_| t.borders));
                    e.map_or(0.0, |e| f64::from(e.width.clamp(0.0, 12.0)))
                };
                pads[TOP] += line(TOP, if r == 0 { 0 } else { 4 });
                pads[LEFT] += line(LEFT, if c == 0 { 1 } else { 5 }) / 2.0;
                if r + rs == n {
                    pads[BOTTOM] += line(BOTTOM, 2);
                }
            }
            // The paragraphs of a file's table have the space that their styles say.
            let plain = if place.is_some() { None } else { Some(&cell_look) };
            let blocks = story(&paras, plain, (w - pads_at(r, c)[LEFT] - pads[RIGHT]).max(8.0), page_h, env, depth + 1, None);
            let content = blocks.last().map_or(0.0, |b| b.y + b.h + b.after);
            let key = (r as u32, c as u32);
            let notes = if env.doc.footnotes.is_empty() { Vec::new() } else { paras.iter().flat_map(|p| note_marks(&p.text(), env.doc.footnotes.len())).map(|m| m.1).collect() };
            cells.push(CellLay { r, c, rs, cs, x: xs[c].min(xs[c + cs]), w, blocks, content, pads, edges: edges.get(&key).copied(), shade: argb(*shades.get(&key).unwrap_or(&0)), valign: *valigns.get(&key).unwrap_or(&0), notes });
        }
    }
    let mut hs = vec![0.0f64; n];
    for k in cells.iter().filter(|k| k.rs == 1) {
        hs[k.r] = hs[k.r].max(k.content + k.pads[TOP] + k.pads[BOTTOM]);
    }
    for h in &mut hs {
        *h = h.max(if place.is_some() { 1.0 } else { 4.0 });
    }
    for (r, h, exact) in place.map_or(&[][..], |p| &p.heights) {
        if let Some(own) = hs.get_mut(*r as usize) {
            *own = if *exact { f64::from(*h) } else { own.max(f64::from(*h)) };
        }
    }
    for k in cells.iter().filter(|k| k.rs > 1) {
        let have: f64 = hs[k.r..k.r + k.rs].iter().sum();
        hs[k.r + k.rs - 1] += (k.content + k.pads[TOP] + k.pads[BOTTOM] - have).max(0.0);
    }
    // A row of a file goes on over pages unless the file says no. At least the first line of each cell stays with the row.
    let first_part = (0..n)
        .map(|r| {
            place.filter(|p| !p.whole.contains(&(r as u32)) && !p.heights.iter().any(|h| h.0 as usize == r && h.2))?;
            Some(cells.iter().filter(|k| k.r == r).map(|k| k.pads[TOP] + k.blocks.first().map_or(0.0, first_lines)).fold(0.0, f64::max).min(hs[r]))
        })
        .collect();
    let mut ys = vec![0.0];
    for h in hs {
        ys.push(ys[ys.len() - 1] + h);
    }
    TableLay { id: next_id(), xs, ys, cells, first_part, borders: t.borders, border_style: t.border_style, lines: t.lines.clone(), repeat_header: t.repeat_header }
}

/// The number or bullet of each paragraph.
pub fn labels_of(ps: &[Para], doc: &Doc) -> Vec<String> {
    geo::labels(ps, &|l| doc.looks.bullet(l))
}

/// Tables in cells of tables up to here are tables.
const DEEPEST: usize = 8;

/// The page around a header, from the corner of the header.
fn header_area(s: &PageSetup, top: f64, width: f64, y: f64) -> Area {
    let mut a = Area::page(s, (f64::from(s.left), f64::from(s.left) + width), y + top);
    a.h.iter_mut().for_each(|r| *r = (r.0 - f64::from(s.left), r.1 - f64::from(s.left)));
    a.v.iter_mut().for_each(|r| *r = (r.0 - top, r.1 - top));
    a
}

/// The paragraphs of one frame, each with its first line from the top of the frame.
pub struct Framed {
    /// The paragraph after them.
    pub end: usize,
    pub w: f64,
    pub h: f64,
    pub lays: Vec<(f64, Rc<ParaLay>)>,
}

impl Framed {
    /// `lay` gives a paragraph at a width.
    pub fn new(ps: &[Para], first: usize, f: &geo::TextFrame, width: f64, env: Env, lay: &mut dyn FnMut(usize, f64) -> Rc<ParaLay>) -> Framed {
        let looks = &env.doc.looks;
        let same = |j: &usize| geo::frame_of(&ps[*j], &looks.of(&ps[*j])) == Some(*f) && !(ps[*j - 1].section_break || ps[*j].page_break);
        let end = (first + 1..ps.len()).take_while(same).last().unwrap_or(first) + 1;
        // A frame without a width is as wide as its longest line.
        let w = if f.w > 0.0 {
            f64::from(f.w)
        } else {
            let far = |l: &ParaLay| l.lines.iter().map(|k| k.width).fold(0.0, f64::max) + l.layout.indent().max(0) as f64 / f64::from(pango::SCALE) + l.x;
            (first..end).map(|j| far(&lay(j, width)) + f64::from(geo::place(&ps[j], &looks.of(&ps[j])).right)).fold(1.0, f64::max).min(width) + 0.5
        };
        let (mut h, mut lays) = (0.0, Vec::new());
        for j in first..end {
            let l = lay(j, w);
            let (before, after) = spaces(ps, j, &looks.of(&ps[j]), looks);
            h += before + l.over;
            lays.push((h, l.clone()));
            h += l.height + l.under + after;
        }
        let own = f64::from(f.h);
        Framed { end, w, h: if f.exact && own > 0.0 { own } else { h.max(own) }, lays }
    }

    /// The part of the page that text keeps clear, for a frame at (x, y).
    pub fn zone(&self, f: &geo::TextFrame, x: f64, y: f64) -> Zone {
        let (a, b) = (f64::from(f.gap.0), f64::from(f.gap.1));
        Zone { x0: x - a, x1: x + self.w + a, y0: y - b, y1: y + self.h + b, whole: f.alone }
    }
}

/// Paragraphs under each other in a cell. `plain` is the look of paragraphs that have the body style there.
/// `header` is the page of a header or footer, and the height of its top there.
pub fn story(ps: &[Para], plain: Option<&Look>, width: f64, page_h: f64, env: Env, depth: usize, header: Option<(&PageSetup, f64)>) -> Vec<Block> {
    let labels = labels_of(ps, env.doc);
    let mut y = 0.0;
    let mut out: Vec<Block> = Vec::new();
    let mut zones: Vec<Zone> = Vec::new();
    // The end of the paragraphs that stand in a frame.
    let mut framed = 0;
    for (i, p) in ps.iter().enumerate().filter(|(_, p)| env.show_hidden || !p.is_hidden()) {
        if i < framed {
            continue;
        }
        if let Some(((s, top_at), f)) = header.zip(geo::frame_of(p, &env.doc.looks.of(p))) {
            let g = Framed::new(ps, i, &f, width, env, &mut |j, w| Rc::new(paragraph(&ps[j], &env.doc.looks.of(&ps[j]), w, &labels[j], joined(ps, j, &env.doc.looks), env, &[], depth)));
            framed = g.end;
            let (x, top) = art::spot_in(&f.x, &f.y, (g.w, g.h), &header_area(s, top_at, width, y));
            zones.push(g.zone(&f, x, top));
            out.extend(g.lays.into_iter().enumerate().map(|(k, (dy, lay))| Block { para: i + k, x, y: top + dy, h: lay.height, after: 0.0, kind: BlockKind::Text(lay) }));
            continue;
        }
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
        } else if let Some(t) = p.table.as_ref() {
            // Tables in tables in tables: the deepest shows the text of those in it.
            let flat = (depth >= DEEPEST).then(|| {
                let mut t = t.clone();
                t.flatten_cells();
                t
            });
            let t = flat.as_ref().unwrap_or(t);
            BlockKind::Table(Rc::new(table(t, &look, width, page_h, env, depth)))
        } else if let Some(t) = &p.text_box {
            BlockKind::Box(Rc::new(text_box(t, p.align, &look, width)))
        } else {
            BlockKind::Text(Rc::new(paragraph(p, &look, width, &labels[i], if plain.is_none() { joined(ps, i, &env.doc.looks) } else { Joined::default() }, env, &[], depth)))
        };
        let (before, after) = spaces(ps, i, &look, &env.doc.looks);
        if i > 0 || plain.is_none() && !env.doc.looks.bare_top {
            y += before;
        }
        let mut kind = kind;
        if let BlockKind::Text(lay) = &kind {
            let area = match header {
                // The top of a header is at its own height on the page.
                Some((s, top)) => header_area(s, top, width, y),
                None => Area::cell(0.0, width, 0.0, y),
            };
            let own: Vec<Zone> = lay.floats.iter().filter_map(|f| f.zone(f.place(&area))).collect();
            zones.extend(&own);
            if zones.iter().any(|z| z.y0 < y + lay.over + lay.height && z.y1 > y) {
                let near: Vec<Zone> = zones.iter().filter(|z| !(own.contains(z) && art::passes(p, z, y))).map(|z| z.from(0.0, y + lay.over)).collect();
                kind = BlockKind::Text(Rc::new(paragraph(p, &look, width, &labels[i], if plain.is_none() { joined(ps, i, &env.doc.looks) } else { Joined::default() }, env, &near, depth)));
            }
        } else {
            y = art::clear(&zones, y, kind.height(), (0.0, width));
        }
        let (over, under) = if let BlockKind::Text(p) = &kind { (p.over, p.under) } else { (0.0, 0.0) };
        y += over;
        let h = kind.height() + under;
        // The space under the last paragraph counts in a cell of a file.
        let after = if i + 1 < ps.len() || plain.is_none() && !(header.is_none() && env.doc.looks.tight_cells) { after } else { 0.0 };
        out.push(Block { para: i, x: 0.0, y, h, after, kind });
        y += h + after;
    }
    // A cell holds the objects that its text goes around.
    if let (Some(b), Some(end)) = (out.last_mut(), zones.iter().map(|z| z.y1).reduce(f64::max)) {
        b.after = b.after.max(end - b.y - b.h);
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
    if let Some(g) = &l.geo {
        g.hash_into(h);
    }
}

fn hash_runs(h: &mut impl Hasher, runs: &[Run]) {
    runs.len().hash(h);
    for r in runs {
        r.text.hash(h);
        ((r.b, r.i, r.off, r.u), r.color, r.strike, r.hl, r.va, r.rev, r.u_style, r.small_caps, r.double_strike, r.caps).hash(h);
        r.hidden.hash(h);
        (&r.font, r.link.is_some()).hash(h);
        hash_f(h, r.size);
        hash_f(h, r.spacing);
        if let Some(o) = &r.art {
            o.hash_into(h);
        } else if let Some(o) = &r.object {
            std::sync::Arc::as_ptr(o).hash(h);
        }
    }
}

fn hash_image(h: &mut impl Hasher, im: &documents_core::doc::Image) {
    (pics::key(&im.bytes), im.w, im.h, im.rotation).hash(h);
    [im.frac, im.crop_l, im.crop_t, im.crop_r, im.crop_b].iter().for_each(|v| hash_f(h, *v));
}

/// Everything of a paragraph that changes how it is laid out.
pub fn hash_para(h: &mut impl Hasher, p: &Para) {
    (p.style.index(), &p.style_id, p.align, p.level, p.drop_cap, p.hidden).hash(h);
    hash_runs(h, &p.runs);
    [p.indent, p.first_line, p.line.unwrap_or(-1.0), p.before.unwrap_or(-1.0), p.after.unwrap_or(-1.0)].iter().for_each(|v| hash_f(h, *v));
    if let Some(g) = &p.geo {
        g.hash_into(h);
        // The level of the list gives the place and the look of the number.
        if g.list.is_some() {
            if let Some(l) = geo::place(p, &Look::default()).level {
                [l.left, l.first, l.size, l.stop.unwrap_or(-1.0)].iter().for_each(|v| hash_f(h, *v));
                (l.after, l.align, &l.font, l.color, l.bold, l.italic).hash(h);
            }
        }
    }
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
        if let Some(p) = &t.place {
            [p.x, p.width].iter().chain(&p.pads).chain(p.cell_pads.iter().flat_map(|c| &c.1)).for_each(|v| hash_f(h, *v));
            (format!("{:?}", p.float), p.rtl).hash(h);
            p.align.hash(h);
            p.cell_pads.iter().for_each(|c| c.0.hash(h));
            for (r, v, e) in &p.heights {
                (r, v.to_bits(), e).hash(h);
            }
            for (k, e) in &p.edges {
                (k, e.map(|e| e.map(|e| (e.width.to_bits(), e.color)))).hash(h);
            }
        }
        for (k, ps) in &t.rich {
            k.hash(h);
            ps.iter().for_each(|p| hash_para(h, p));
        }
    }
}
