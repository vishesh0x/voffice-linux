//! Draws a sheet: cells with their formats, borders, conditional formats, sparklines, notes, pictures and charts.
//! Lengths are pixels of 1/96 inch at 100 % zoom, as Excel counts them.

use crate::chart::{self, Chart, Kind};
use crate::fonts::{self, pt, units};
use crate::ink::{mix, Ink};
use crate::pics;
use cairo::Context;
use documents_core::core_more::cond_meets;
use documents_core::sheet_analysis as an;
use documents_core::{col_name, Book, Border, CellFmt, ChartSpec, CondRule, Sheet, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

pub const ROWS: u32 = 1_048_576;
pub const COLS: u32 = 16_384;
const COL_W: f64 = 72.0;
const ROW_H: f64 = 20.0;

/// The sizes of the rows or columns: a default, and the ones that differ.
#[derive(Clone, Debug)]
pub struct Axis {
    pub default: f64,
    pub count: u32,
    /// (index, size, how much all special ones before this one add to the default)
    special: Vec<(u32, f64, f64)>,
}

impl Axis {
    pub fn new(default: f64, count: u32, sizes: impl IntoIterator<Item = (u32, f64)>) -> Axis {
        let map: std::collections::BTreeMap<u32, f64> = sizes.into_iter().filter(|(i, _)| *i < count).collect();
        let mut add = 0.0;
        let special = map
            .into_iter()
            .map(|(i, s)| {
                let e = (i, s, add);
                add += s - default;
                e
            })
            .collect();
        Axis { default, count, special }
    }

    pub fn size(&self, i: u32) -> f64 {
        self.special.binary_search_by_key(&i, |e| e.0).map_or(self.default, |k| self.special[k].1)
    }

    /// Where row or column `i` starts.
    pub fn pos(&self, i: u32) -> f64 {
        let k = self.special.partition_point(|e| e.0 < i);
        let add = k.checked_sub(1).map_or(0.0, |k| self.special[k].2 + self.special[k].1 - self.default);
        f64::from(i) * self.default + add
    }

    /// The row or column at a place (the last one past the end). Hidden ones are never the answer.
    pub fn at(&self, p: f64) -> u32 {
        let (mut lo, mut hi) = (0u32, self.count - 1);
        while lo < hi {
            let mid = lo + (hi - lo).div_ceil(2);
            if self.pos(mid) <= p { lo = mid } else { hi = mid - 1 }
        }
        lo
    }

    pub fn total(&self) -> f64 {
        self.pos(self.count)
    }

    pub fn hidden(&self, i: u32) -> bool {
        self.size(i) <= 0.0
    }

    /// The next one that shows from `i` in a direction, or `i` when there is none.
    pub fn step(&self, i: u32, forward: bool) -> u32 {
        let mut k = i;
        loop {
            k = match (forward, k) {
                (true, k) if k + 1 < self.count => k + 1,
                (false, k) if k > 0 => k - 1,
                _ => return i,
            };
            if !self.hidden(k) {
                return k;
            }
        }
    }
}

pub fn col_px(chars: f32) -> f64 {
    (f64::from(chars.clamp(0.0, 255.0)) * 7.0 + 5.0).round()
}

pub fn px_col(px: f64) -> f32 {
    ((px - 5.0) / 7.0).clamp(0.0, 255.0) as f32
}

#[derive(Clone, Debug)]
pub struct Grid {
    pub cols: Axis,
    pub rows: Axis,
}

impl Grid {
    pub fn of(s: &Sheet) -> Grid {
        let mut cw: HashMap<u32, f64> = s.col_width_entries().into_iter().map(|(c, w)| (c, col_px(w))).collect();
        s.hidden_cols.iter().for_each(|c| _ = cw.insert(*c, 0.0));
        let cols = Axis::new(COL_W, COLS, cw);
        let mut rh: HashMap<u32, f64> = s.row_heights.iter().map(|(r, h)| (*r, f64::from(*h) * 4.0 / 3.0)).collect();
        // Rows without a height of their own grow with their text, as in Excel.
        let mut need: HashMap<u32, f64> = HashMap::new();
        for (r, c, f) in s.fmt_entries() {
            if rh.contains_key(&r) || (!f.wrap && f.size <= 24) || need.len() > 5000 {
                continue;
            }
            let mut h = f64::from(if f.size > 0 { f.size } else { 22 }) / 2.0 * 4.0 / 3.0 * 1.36;
            // Excel leaves merged cells out when it fits a row.
            if f.wrap && !s.merges.iter().any(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c)) {
                let t = s.raw(r, c);
                if t.len() > 3 && t.len() < 20_000 && !t.starts_with('=') {
                    let l = cell_layout(&t, &f);
                    l.set_width(units((cols.size(c) - 8.0).max(8.0)));
                    l.set_wrap(pango::WrapMode::WordChar);
                    h = h.max(fonts::size(&l).1 + 4.0);
                }
            }
            let e = need.entry(r).or_insert(0.0);
            *e = e.max(h);
        }
        rh.extend(need.into_iter().filter(|(_, h)| *h > ROW_H).map(|(r, h)| (r, h.min(546.0))));
        s.hidden_rows.iter().for_each(|r| _ = rh.insert(*r, 0.0));
        if let Some(f) = &s.filter {
            (f.row + 1..s.rows()).filter(|r| !s.row_visible(*r)).for_each(|r| _ = rh.insert(r, 0.0));
        }
        Grid { cols, rows: Axis::new(ROW_H, ROWS, rh) }
    }
}

/// The part of a sheet that a widget shows. `x` and `y` are how far the moving part is scrolled, in sheet pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
    pub zoom: f64,
    pub headers: bool,
}

impl View {
    pub fn head(&self) -> (f64, f64) {
        if self.headers { ((46.0 * self.zoom).max(34.0).round(), (22.0 * self.zoom).max(18.0).round()) } else { (0.0, 0.0) }
    }

    /// Where a sheet x is on the widget, for a column.
    fn place(a: &Axis, frozen: u32, scroll: f64, zoom: f64, head: f64, p: f64) -> f64 {
        let edge = a.pos(frozen);
        head + if p < edge { p } else { p - scroll } * zoom
    }

    /// The box of a range of cells on the widget. A range over the frozen edge gets its whole box.
    pub fn rect(&self, g: &Grid, s: &Sheet, r1: u32, c1: u32, r2: u32, c2: u32) -> (f64, f64, f64, f64) {
        let (hw, hh) = self.head();
        let px = |c: u32, p: f64| if c < s.freeze_cols { hw + p * self.zoom } else { hw + (p - self.x) * self.zoom };
        let py = |r: u32, p: f64| if r < s.freeze_rows { hh + p * self.zoom } else { hh + (p - self.y) * self.zoom };
        let (x0, y0) = (px(c1, g.cols.pos(c1)), py(r1, g.rows.pos(r1)));
        let (x1, y1) = (px(c2, g.cols.pos(c2 + 1)), py(r2, g.rows.pos(r2 + 1)));
        (x0, y0, x1 - x0, y1 - y0)
    }

    /// The cell at a place of the widget.
    pub fn cell_at(&self, g: &Grid, s: &Sheet, x: f64, y: f64) -> (u32, u32) {
        let (hw, hh) = self.head();
        let un = |a: &Axis, frozen: u32, scroll: f64, p: f64| {
            let p = p.max(0.0) / self.zoom;
            a.at(if p < a.pos(frozen) { p } else { p + scroll })
        };
        (un(&g.rows, s.freeze_rows, self.y, y - hh), un(&g.cols, s.freeze_cols, self.x, x - hw))
    }

    /// The scroll that brings a cell into view, or the current one.
    pub fn reveal(&self, g: &Grid, s: &Sheet, r: u32, c: u32) -> (f64, f64) {
        let (hw, hh) = self.head();
        let fit = |a: &Axis, frozen: u32, i: u32, scroll: f64, room: f64| {
            if i < frozen {
                return scroll;
            }
            let edge = a.pos(frozen);
            let (p0, p1) = (a.pos(i), a.pos(i + 1));
            let room = room / self.zoom - edge;
            if p0 - scroll < edge { p0 - edge } else if p1 - scroll > edge + room { (p1 - edge - room).min(p0 - edge) } else { scroll }
        };
        (fit(&g.cols, s.freeze_cols, c, self.x, self.w - hw), fit(&g.rows, s.freeze_rows, r, self.y, self.h - hh))
    }
}

/// The colours of the parts that are the app's and not the file's.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub grid: u32,
    pub head: u32,
    pub head_ink: u32,
    pub head_line: u32,
    pub frozen: u32,
}

impl Look {
    pub const PRINT: Look = Look { grid: 0xFFD4_D0C8, head: 0xFFF0_EEE9, head_ink: 0xFF5C_5850, head_line: 0xFFC9_C3B6, frozen: 0xFF8C_877D };
}

const INK: u32 = 0xFF1A_1917;
const NEGATIVE: u32 = 0xFFC0_0000;

fn font_px(f: &CellFmt) -> f64 {
    f64::from(if f.size > 0 { f.size } else { 22 }) / 2.0 * 4.0 / 3.0
}

fn cell_layout(text: &str, f: &CellFmt) -> pango::Layout {
    let l = fonts::layout(text, &fonts::desc(Some("Calibri"), font_px(f), f.bold, f.italic));
    if f.underline {
        let a = fonts::no_hyphens();
        a.insert(pango::AttrInt::new_underline(pango::Underline::SingleLine));
        l.set_attributes(Some(&a));
    }
    l
}

/// Keeps what is slow to make between two drawings: text layouts, and the numbers behind conditional formats.
#[derive(Default)]
pub struct Painter {
    layouts: HashMap<u64, (pango::Layout, bool)>,
    stats: HashMap<usize, Vec<f64>>,
}

struct CellLook {
    fmt: CellFmt,
    fill: u32,
    bar: Option<(f64, f64, u32)>,
    icon: Option<(u8, usize)>,
}

impl Painter {
    /// Call after a change of cells or formats.
    pub fn changed(&mut self) {
        self.stats.clear();
    }

    fn text(&mut self, t: &str, f: &CellFmt, width: Option<f64>) -> pango::Layout {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (t, f.bold, f.italic, f.underline, f.size, width.map(units)).hash(&mut h);
        let e = self.layouts.entry(h.finish()).or_insert_with(|| {
            let l = cell_layout(t, f);
            if let Some(w) = width {
                l.set_width(units(w));
                l.set_wrap(pango::WrapMode::WordChar);
            } else {
                l.set_single_paragraph_mode(true);
            }
            (l, true)
        });
        e.1 = true;
        e.0.clone()
    }

    fn stats(&mut self, k: usize, rule: &CondRule, book: &Book, i: usize) -> &[f64] {
        self.stats.entry(k).or_insert_with(|| {
            let s = &book.sheets[i];
            let (r2, c2) = (rule.r2.min(s.rows()), rule.c2.min(s.cols()));
            let mut v = Vec::new();
            for r in rule.r1..=r2 {
                for c in rule.c1..=c2 {
                    if let Value::Number(n) = s.value_in(r, c, &book.sheets) {
                        if n.is_finite() {
                            v.push(n);
                        }
                    }
                }
            }
            v.sort_by(f64::total_cmp);
            v
        })
    }

    /// The format of a cell with its conditional formats applied.
    fn look(&mut self, book: &Book, i: usize, r: u32, c: u32, v: &Value, shown: &str) -> CellLook {
        let s = &book.sheets[i];
        let fmt = s.fmt_of(r, c);
        let mut out = CellLook { fill: fmt.fill, fmt, bar: None, icon: None };
        let num = if let Value::Number(n) = v { Some(*n).filter(|n| n.is_finite()) } else { None };
        let mut cell_rule = false;
        for (k, rule) in s.cond.iter().enumerate() {
            if r < rule.r1 || r > rule.r2 || c < rule.c1 || c > rule.c2 {
                continue;
            }
            let hit = match rule.kind {
                0 => !cell_rule && cond_meets(i32::from(rule.op), &rule.v1, &rule.v2, num, shown),
                1..=4 => {
                    let Some(n) = num else { continue };
                    let vals = self.stats(k, rule, book, i);
                    let (Some(&lo), Some(&hi)) = (vals.first(), vals.last()) else { continue };
                    match rule.kind {
                        1 => {
                            let lo = rule.v1.trim().parse().unwrap_or(lo);
                            let hi = rule.v2.trim().parse().unwrap_or(hi);
                            // Bars start at zero when the numbers are all on one side of it.
                            let (lo, hi) = if rule.v1.trim().is_empty() && lo > 0.0 { (0.0, hi) } else { (lo, hi) };
                            let f = |v: f64| if hi > lo { ((v - lo) / (hi - lo)).clamp(0.0, 1.0) } else { 0.5 };
                            let zero = f(0.0f64.clamp(lo.min(hi), hi.max(lo)));
                            out.bar = Some((zero.min(f(n)), zero.max(f(n)), rule.fill));
                            false
                        }
                        2 => {
                            let rgb = an::Rgb::from_argb;
                            let col = if rule.color2 == 0 {
                                an::color_scale_2(n, lo, hi, rgb(rule.fill), rgb(rule.color3))
                            } else {
                                let p = rule.v1.trim().parse::<f64>().ok().filter(|p| (0.0..=100.0).contains(p)).unwrap_or(50.0);
                                let mid = an::percentile(vals, p / 100.0).unwrap_or((lo + hi) / 2.0);
                                an::color_scale_3(n, lo, mid, hi, rgb(rule.fill), rgb(rule.color2), rgb(rule.color3))
                            };
                            out.fill = col.to_argb() | 0xFF00_0000;
                            false
                        }
                        3 => {
                            let at = if hi > lo { (n - lo) / (hi - lo) * 100.0 } else { 50.0 };
                            let own: Vec<f64> = rule.v1.split(',').filter_map(|t| t.trim().parse().ok()).collect();
                            let own = if own.is_empty() { vec![33.0, 67.0] } else { own };
                            out.icon = Some((rule.op, own.iter().filter(|t| at >= **t).count().min(2)));
                            false
                        }
                        _ => {
                            let avg = vals.iter().sum::<f64>() / vals.len() as f64;
                            let count = rule.v1.trim().trim_end_matches('%').parse::<f64>().unwrap_or(10.0);
                            let k = if rule.v2 == "%" { count / 100.0 * vals.len() as f64 } else { count };
                            let k = (k.ceil().max(1.0) as usize).min(vals.len());
                            match rule.op { 2 => n > avg, 3 => n < avg, 1 => n <= vals[k - 1], _ => n >= vals[vals.len() - k] }
                        }
                    }
                }
                _ => false,
            };
            if hit {
                cell_rule |= rule.kind == 0;
                if rule.fill != 0 {
                    out.fill = rule.fill;
                }
                if rule.color != 0 {
                    out.fmt.color = rule.color;
                }
                out.fmt.bold |= rule.bold;
            }
        }
        out
    }

    /// Draws the sheet for a widget of the size of the view.
    pub fn paint(&mut self, cr: &Context, book: &Book, i: usize, g: &Grid, v: &View, look: &Look) {
        let Some(s) = book.sheets.get(i) else { return };
        let (hw, hh) = v.head();
        let z = v.zoom;
        cr.fill_rect(0.0, 0.0, v.w, v.h, 0xFFFF_FFFF);
        let (fx, fy) = (g.cols.pos(s.freeze_cols), g.rows.pos(s.freeze_rows));
        let (fw, fh) = (fx * z, fy * z);
        // Four parts: the frozen corner, the frozen rows, the frozen columns, and the part that moves.
        for (part, x0, y0, w, h) in [
            ((true, true), hw, hh, fw, fh),
            ((false, true), hw + fw, hh, v.w - hw - fw, fh),
            ((true, false), hw, hh + fh, fw, v.h - hh - fh),
            ((false, false), hw + fw, hh + fh, v.w - hw - fw, v.h - hh - fh),
        ] {
            if w <= 0.0 || h <= 0.0 {
                continue;
            }
            let sx = if part.0 { 0.0 } else { fx + v.x };
            let sy = if part.1 { 0.0 } else { fy + v.y };
            cr.saved(|cr| {
                cr.rectangle(x0, y0, w, h);
                cr.clip();
                cr.translate(x0 - sx * z, y0 - sy * z);
                cr.scale(z, z);
                self.cells(cr, book, i, g, (sx, sy, w / z, h / z), look, z);
            });
        }
        let line = |x0: f64, y0: f64, x1: f64, y1: f64| cr.segment(x0, y0, x1, y1, 1.0, look.frozen);
        if s.freeze_cols > 0 {
            line((hw + fw).round() - 0.5, 0.0, (hw + fw).round() - 0.5, v.h);
        }
        if s.freeze_rows > 0 {
            line(0.0, (hh + fh).round() - 0.5, v.w, (hh + fh).round() - 0.5);
        }
        self.trim();
    }

    fn trim(&mut self) {
        if self.layouts.len() > 20_000 {
            self.layouts.retain(|_, e| std::mem::replace(&mut e.1, false));
        }
    }

    /// Draws the cells in a box of the sheet; the context is in sheet pixels.
    #[allow(clippy::too_many_arguments)]
    fn cells(&mut self, cr: &Context, book: &Book, i: usize, g: &Grid, (x, y, w, h): (f64, f64, f64, f64), look: &Look, z: f64) {
        let s = &book.sheets[i];
        let (r0, r1) = (g.rows.at(x.min(0.0) + y), g.rows.at(y + h));
        let (c0, c1) = (g.cols.at(x), g.cols.at(x + w));
        let hair = 1.0 / z;
        let cols: Vec<(u32, f64, f64)> = (c0..=c1).map(|c| (c, g.cols.pos(c), g.cols.size(c))).filter(|c| c.2 > 0.0).collect();
        let rows: Vec<(u32, f64, f64)> = (r0..=r1).map(|r| (r, g.rows.pos(r), g.rows.size(r))).filter(|r| r.2 > 0.0).collect();
        let merges: Vec<[u32; 4]> = s.merges.iter().filter(|m| m[0] <= r1 && m[2] >= r0 && m[1] <= c1 && m[3] >= c0).copied().collect();
        let merge_at = |r: u32, c: u32| merges.iter().find(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c));
        let has_rows = s.rows();
        let has_cols = s.cols();
        if !s.hide_gridlines {
            cr.color(look.grid);
            cr.set_line_width(hair);
            for (_, cx, cw) in &cols {
                let p = ((cx + cw) * z).round() / z - hair / 2.0;
                cr.move_to(p, y);
                cr.line_to(p, y + h);
            }
            for (_, ry, rh) in &rows {
                let p = ((ry + rh) * z).round() / z - hair / 2.0;
                cr.move_to(x, p);
                cr.line_to(x + w, p);
            }
            let _ = cr.stroke();
        }
        // The cells to draw: each visible one, a merged one once with its whole box, and the last cell with text on the
        // left of the view, because its text can come into the view.
        let mut list: Vec<(u32, u32, f64, f64, f64, f64)> = Vec::new();
        for m in &merges {
            let (mx, my) = (g.cols.pos(m[1]), g.rows.pos(m[0]));
            list.push((m[0], m[1], mx, my, g.cols.pos(m[3] + 1) - mx, g.rows.pos(m[2] + 1) - my));
        }
        for &(r, ry, rh) in &rows {
            if r < has_rows {
                if let Some(c) = (c0.saturating_sub(40)..c0).rev().find(|&c| !s.raw(r, c).is_empty()) {
                    if merge_at(r, c).is_none() {
                        list.push((r, c, g.cols.pos(c), ry, g.cols.size(c), rh));
                    }
                }
            }
            for &(c, cx, cw) in &cols {
                if merges.is_empty() || merge_at(r, c).is_none() {
                    list.push((r, c, cx, ry, cw, rh));
                }
            }
        }
        let mut texts = Vec::new();
        let mut lines = Vec::new();
        for (r, c, cx, cy, cw, ch) in list {
            let used = r < has_rows && c < has_cols;
            let value = if used { s.value_in(r, c, &book.sheets) } else { Value::Text(String::new()) };
            let shown = if used { s.shown_in(r, c, &book.sheets) } else { String::new() };
            let k = self.look(book, i, r, c, &value, &shown);
            if k.fill >> 24 != 0 {
                cr.fill_rect(cx, cy, cw, ch, k.fill);
            }
            if let Some((a, b, color)) = k.bar.filter(|b| b.1 > b.0) {
                cr.fill_rect(cx + 2.0 + (cw - 4.0) * a, cy + 2.0, (cw - 4.0) * (b - a), ch - 4.0, mix(color | 0xFF00_0000, 0xFFFF_FFFF, 0.35));
            }
            if k.fmt.border.iter().any(|b| b.style != 0) {
                lines.push((cx, cy, cw, ch, k.fmt.border));
            }
            if !shown.is_empty() || k.icon.is_some() {
                texts.push((r, c, cx, cy, cw, ch, k, value, shown));
            }
        }
        for sp in s.sparklines.iter().filter(|p| (r0..=r1).contains(&p.r) && (c0..=c1).contains(&p.c)) {
            sparkline(cr, book, i, sp, g.cols.pos(sp.c), g.rows.pos(sp.r), g.cols.size(sp.c), g.rows.size(sp.r));
        }
        for (r, c, cx, cy, cw, ch, k, value, shown) in texts {
            self.cell_text(cr, s, g, &merges, (r, c), (cx, cy, cw, ch), &k, &value, &shown);
        }
        for (cx, cy, cw, ch, b) in lines {
            borders(cr, cx, cy, cw, ch, &b);
        }
        for (r, c) in s.comments.keys().filter(|(r, c)| (r0..=r1).contains(r) && (c0..=c1).contains(c)) {
            let (cx, cy) = (g.cols.pos(*c + 1), g.rows.pos(*r));
            cr.move_to(cx - 8.0, cy);
            cr.line_to(cx, cy);
            cr.line_to(cx, cy + 8.0);
            cr.close_path();
            cr.color(0xFFC4_421A);
            let _ = cr.fill();
        }
        for p in &s.pictures {
            let (px, py, pw, ph) = picture_box(g, p);
            if let Some(surface) = pics::get(&p.data) {
                pics::draw(cr, &surface, px, py, pw, ph, pics::Crop::default(), 1.0);
            }
        }
        for (k, spec) in s.charts.iter().enumerate() {
            let b = chart_box(g, s, k);
            if b.0 < x + w && b.0 + b.2 > x && b.1 < y + h && b.1 + b.3 > y {
                sheet_chart(cr, book, i, spec, b);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn cell_text(&mut self, cr: &Context, s: &Sheet, g: &Grid, merges: &[[u32; 4]], (r, c): (u32, u32), (x, y, w, h): (f64, f64, f64, f64), k: &CellLook, value: &Value, shown: &str) {
        let f = &k.fmt;
        let mut left = 4.0;
        if let Some((set, level)) = k.icon {
            let colors = [0xFFC0_392B, 0xFFD6_9A00, 0xFF2E_7D32];
            let glyph = match set { 1 => "●", 2 => "⚑", _ => ["▼", "▶", "▲"][level] };
            let l = fonts::layout(glyph, &fonts::desc(Some("Arial"), font_px(f) * 0.85, false, false));
            cr.color(colors[level]);
            cr.text(x + 3.0, y + (h - fonts::size(&l).1) / 2.0, &l);
            left += font_px(f) * 1.1;
        }
        if shown.is_empty() {
            return;
        }
        let number = matches!(value, Value::Number(_));
        let align = match f.align {
            1..=3 => f.align,
            _ => match value { Value::Number(_) => 3, Value::Bool(_) => 2, _ if shown.starts_with('#') && s.raw(r, c).starts_with('=') => 2, _ => 1 },
        };
        let room = w - left - 4.0;
        let wrap = f.wrap || shown.contains('\n');
        let mut l = self.text(shown, f, wrap.then_some(room.max(4.0)));
        let (mut tw, mut th) = fonts::size(&l);
        if f.shrink && !wrap && tw > room && room > 2.0 {
            let small = CellFmt { size: ((f64::from(if f.size > 0 { f.size } else { 22 }) * room / tw).floor().max(4.0)) as u16, ..*f };
            l = self.text(shown, &small, None);
            (tw, th) = fonts::size(&l);
        }
        // Numbers that do not fit show #### (a cut number would be a wrong number).
        if number && !wrap && tw > room + 2.0 && f.rotation == 0 {
            let one = fonts::size(&self.text("#", f, None)).0.max(1.0);
            l = self.text(&"#".repeat(((room / one) as usize).clamp(1, 255)), f, None);
            (tw, th) = fonts::size(&l);
        }
        l.set_alignment(match align { 2 => pango::Alignment::Center, 3 => pango::Alignment::Right, _ => pango::Alignment::Left });
        let tx = if wrap { x + left } else { match align { 2 => x + (w - tw) / 2.0, 3 => x + w - 4.0 - tw, _ => x + left } };
        let ty = match f.valign { 1 => y + 1.0, 2 => y + (h - th) / 2.0, _ => y + h - th - 1.0 };
        let ty = if wrap { ty.max(y) } else { ty };
        // Text goes over empty cells beside it; numbers and wrapped text stay in their cell.
        let (mut x0, mut x1) = (x, x + w);
        if !number && !wrap && f.rotation == 0 && tw > room {
            let free = |c: u32| s.raw(r, c).is_empty() && !merges.iter().any(|m| (m[0]..=m[2]).contains(&r) && (m[1]..=m[3]).contains(&c));
            let mut n = merges.iter().find(|m| m[0] == r && m[1] == c).map_or(c, |m| m[3]) + 1;
            while tx + tw > x1 && n < COLS && free(n) {
                x1 += g.cols.size(n);
                n += 1;
            }
            let mut p = c;
            while tx < x0 && p > 0 && free(p - 1) {
                p -= 1;
                x0 -= g.cols.size(p);
            }
        }
        let ink = if f.num == 15 && matches!(value, Value::Number(n) if *n < 0.0) { NEGATIVE } else if f.color != 0 { f.color | 0xFF00_0000 } else { INK };
        cr.saved(|cr| {
            cr.rectangle(x0, y, x1 - x0 - 0.5, h);
            cr.clip();
            cr.color(ink);
            match f.rotation {
                0 => cr.text(tx, ty, &l),
                255 => {
                    // Letters under each other.
                    let t: Vec<String> = shown.chars().map(|c| c.to_string()).collect();
                    let v = self.text(&t.join("\n"), f, Some(room.max(4.0)));
                    v.set_alignment(pango::Alignment::Center);
                    cr.text(x + left, y + 2.0, &v);
                }
                deg => {
                    let a = -f64::from(deg).to_radians();
                    let (bw, bh) = (tw * a.cos().abs() + th * a.sin().abs(), tw * a.sin().abs() + th * a.cos().abs());
                    let cx = match align { 2 => x + w / 2.0, 3 if f.align == 3 => x + w - 4.0 - bw / 2.0, _ if f.align == 0 => x + w / 2.0, _ => x + 4.0 + bw / 2.0 };
                    let cy = match f.valign { 1 => y + 2.0 + bh / 2.0, 2 => y + h / 2.0, _ => y + h - 2.0 - bh / 2.0 };
                    cr.translate(cx, cy);
                    cr.rotate(a);
                    cr.text(-tw / 2.0, -th / 2.0, &l);
                }
            }
        });
    }

    /// Draws the column letters and row numbers. `marked` says which are in the selection: 0 no, 1 partly, 2 whole.
    pub fn headers(&mut self, cr: &Context, s: &Sheet, g: &Grid, v: &View, look: &Look, accent: u32, col_mark: &dyn Fn(u32) -> u8, row_mark: &dyn Fn(u32) -> u8) {
        let (hw, hh) = v.head();
        let z = v.zoom;
        let d = fonts::desc(Some("Paper Mono"), (11.5 * z).clamp(9.0, 22.0), false, false);
        let mut cell = |x: f64, y: f64, w: f64, h: f64, t: &str, m: u8| {
            let bg = match m { 2 => accent, 1 => mix(look.head, accent, 0.18), _ => look.head };
            cr.fill_rect(x, y, w, h, bg);
            let mut key = std::collections::hash_map::DefaultHasher::new();
            (t, "head", units(z)).hash(&mut key);
            let e = self.layouts.entry(key.finish()).or_insert_with(|| (fonts::layout(t, &d), true));
            e.1 = true;
            let (tw, th) = fonts::size(&e.0);
            cr.saved(|cr| {
                cr.rectangle(x, y, w, h);
                cr.clip();
                cr.color(if m == 2 { 0xFFFF_FFFF } else { look.head_ink });
                cr.text((x + (w - tw) / 2.0).round(), (y + (h - th) / 2.0).round(), &e.0);
            });
        };
        cr.fill_rect(0.0, 0.0, v.w, hh, look.head);
        cr.fill_rect(0.0, 0.0, hw, v.h, look.head);
        let (fx, fy) = (g.cols.pos(s.freeze_cols), g.rows.pos(s.freeze_rows));
        cr.saved(|cr| {
            cr.rectangle(hw + fx * z, 0.0, v.w, hh);
            cr.clip();
            for c in g.cols.at(fx + v.x)..=g.cols.at(v.x + (v.w - hw) / z) {
                let (p, w) = (View::place(&g.cols, s.freeze_cols, v.x, z, hw, g.cols.pos(c)), g.cols.size(c) * z);
                if w > 0.0 {
                    cell(p, 0.0, w, hh, &col_name(c), col_mark(c));
                    cr.segment(p + w - 0.5, 0.0, p + w - 0.5, hh, 1.0, look.head_line);
                }
            }
        });
        for c in 0..s.freeze_cols {
            let (p, w) = (hw + g.cols.pos(c) * z, g.cols.size(c) * z);
            if w > 0.0 {
                cell(p, 0.0, w, hh, &col_name(c), col_mark(c));
                cr.segment(p + w - 0.5, 0.0, p + w - 0.5, hh, 1.0, look.head_line);
            }
        }
        cr.saved(|cr| {
            cr.rectangle(0.0, hh + fy * z, hw, v.h);
            cr.clip();
            for r in g.rows.at(fy + v.y)..=g.rows.at(v.y + (v.h - hh) / z) {
                let (p, h) = (View::place(&g.rows, s.freeze_rows, v.y, z, hh, g.rows.pos(r)), g.rows.size(r) * z);
                if h > 0.0 {
                    cell(0.0, p, hw, h, &(r + 1).to_string(), row_mark(r));
                    cr.segment(0.0, p + h - 0.5, hw, p + h - 0.5, 1.0, look.head_line);
                }
            }
        });
        for r in 0..s.freeze_rows {
            let (p, h) = (hh + g.rows.pos(r) * z, g.rows.size(r) * z);
            if h > 0.0 {
                cell(0.0, p, hw, h, &(r + 1).to_string(), row_mark(r));
                cr.segment(0.0, p + h - 0.5, hw, p + h - 0.5, 1.0, look.head_line);
            }
        }
        cr.fill_rect(0.0, 0.0, hw, hh, look.head);
        cr.segment(0.0, hh - 0.5, v.w, hh - 0.5, 1.0, look.head_line);
        cr.segment(hw - 0.5, 0.0, hw - 0.5, v.h, 1.0, look.head_line);
    }
}

pub fn picture_box(g: &Grid, p: &documents_core::SheetPic) -> (f64, f64, f64, f64) {
    let px = |emu: i64| emu as f64 / 9525.0;
    (g.cols.pos(p.col) + px(p.dx), g.rows.pos(p.row) + px(p.dy), px(p.cx).max(1.0), px(p.cy).max(1.0))
}

/// Where chart `k` floats. The core keeps no place for a chart, so it is on the right of its cells, and the next ones under it.
pub fn chart_box(g: &Grid, s: &Sheet, k: usize) -> (f64, f64, f64, f64) {
    let (w, h) = (460.0, 280.0);
    let right = s.cols().min(COLS - 1);
    (g.cols.pos(right) + g.cols.default, 20.0 + k as f64 * (h + 20.0), w, h)
}

fn sheet_chart(cr: &Context, book: &Book, i: usize, spec: &ChartSpec, (x, y, w, h): (f64, f64, f64, f64)) {
    // The values come from the whole workbook, so a chart over formulas that read other sheets is right too.
    let s = &book.sheets[i];
    let shown = |r: u32, c: u32| s.shown_in(r, c, &book.sheets);
    let first = spec.r1 + u32::from(spec.header);
    let multi = spec.c2 > spec.c1;
    let last = spec.r2.min(first.saturating_add(2000)).min(s.rows());
    let categories: Vec<String> = (first..=last).map(|r| if multi { shown(r, spec.c1) } else { (r - first + 1).to_string() }).collect();
    let cols = if multi { spec.c1 + 1..=spec.c2.min(spec.c1 + 60) } else { spec.c1..=spec.c1 };
    let series: Vec<(String, Vec<f64>)> = cols
        .enumerate()
        .map(|(k, c)| {
            let name = Some(shown(spec.r1, c)).filter(|n| spec.header && !n.trim().is_empty()).unwrap_or_else(|| format!("Series {}", k + 1));
            (name, (first..=last).map(|r| if let Value::Number(n) = s.value_in(r, c, &book.sheets) { n } else { f64::NAN }).collect())
        })
        .collect();
    let kind = match spec.kind { 1 => Kind::Line, 2 => Kind::Pie, 3 => Kind::Bar, 4 => Kind::Area, 5 => Kind::Doughnut, _ => Kind::Column };
    cr.fill_rect(x, y, w, h, 0xFFFF_FFFF);
    cr.frame_rect(x, y, w, h, 1.0, 0xFFC9_C3B6);
    chart::draw(cr, &Chart { kind, title: &spec.title, categories: &categories, series: &series, ink: INK, font: Some("Calibri") }, x, y, w, h);
}

fn borders(cr: &Context, x: f64, y: f64, w: f64, h: f64, b: &[Border; 4]) {
    let side = |b: Border, x0: f64, y0: f64, x1: f64, y1: f64| {
        if b.style == 0 {
            return;
        }
        let width = match b.style { 2 => 2.0, 3 => 3.0, 7 => 0.5, _ => 1.0 };
        let color = if b.color != 0 { b.color | 0xFF00_0000 } else { 0xFF00_0000 };
        cr.saved(|cr| {
            match b.style {
                5 => cr.set_dash(&[4.0, 3.0], 0.0),
                6 => cr.set_dash(&[1.0, 2.0], 0.0),
                _ => {}
            }
            cr.set_line_cap(cairo::LineCap::Butt);
            if b.style == 4 {
                let (dx, dy) = if x0 == x1 { (1.0, 0.0) } else { (0.0, 1.0) };
                cr.segment(x0 - dx, y0 - dy, x1 - dx, y1 - dy, 0.8, color);
                cr.segment(x0 + dx, y0 + dy, x1 + dx, y1 + dy, 0.8, color);
            } else {
                cr.segment(x0, y0, x1, y1, width, color);
            }
        });
    };
    // A half pixel off, on the grid line of the cell.
    let (l, t, r, bt) = (x - 0.5, y - 0.5, x + w - 0.5, y + h - 0.5);
    side(b[0], l, t, l, bt);
    side(b[1], r, t, r, bt);
    side(b[2], l, t, r, t);
    side(b[3], l, bt, r, bt);
}

#[allow(clippy::too_many_arguments)]
fn sparkline(cr: &Context, book: &Book, i: usize, sp: &documents_core::Sparkline, x: f64, y: f64, w: f64, h: f64) {
    let s = &book.sheets[i];
    let mut vals = Vec::new();
    for r in sp.r1..=sp.r2.min(sp.r1 + 2000) {
        for c in sp.c1..=sp.c2.min(sp.c1 + 2000) {
            if vals.len() < 2000 {
                vals.push(if let Value::Number(n) = s.value_in(r, c, &book.sheets) { Some(n).filter(|n| n.is_finite()) } else { None });
            }
        }
    }
    let nums: Vec<f64> = vals.iter().flatten().copied().collect();
    let (Some(lo), Some(hi)) = (nums.iter().copied().reduce(f64::min), nums.iter().copied().reduce(f64::max)) else { return };
    let color = if sp.color != 0 { sp.color | 0xFF00_0000 } else { 0xFF44_72C4 };
    let (x, y, w, h) = (x + 4.0, y + 3.0, w - 8.0, h - 6.0);
    let n = vals.len();
    if sp.kind == 0 {
        let at = |k: usize, v: f64| (x + if n > 1 { k as f64 / (n - 1) as f64 } else { 0.5 } * w, y + h - if hi > lo { (v - lo) / (hi - lo) } else { 0.5 } * h);
        let mut pen = false;
        cr.new_path();
        for (k, v) in vals.iter().enumerate() {
            match v {
                Some(v) => {
                    let p = at(k, *v);
                    if pen { cr.line_to(p.0, p.1) } else { cr.move_to(p.0, p.1) }
                    pen = true;
                }
                None => pen = false,
            }
        }
        cr.color(color);
        cr.set_line_width(1.5);
        let _ = cr.stroke();
        if sp.markers {
            for (k, v) in vals.iter().enumerate().filter_map(|(k, v)| v.map(|v| (k, v))) {
                let p = at(k, v);
                cr.new_path();
                cr.arc(p.0, p.1, 2.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
        return;
    }
    let slot = w / n as f64;
    let (lo, hi) = (lo.min(0.0), hi.max(0.0));
    for (k, v) in vals.iter().enumerate().filter_map(|(k, v)| v.map(|v| (k, v))) {
        let c = if v < 0.0 { NEGATIVE } else { color };
        let bx = x + slot * (k as f64 + 0.1);
        if sp.kind == 2 {
            if v != 0.0 {
                cr.fill_rect(bx, if v > 0.0 { y } else { y + h / 2.0 }, slot * 0.8, h / 2.0, c);
            }
        } else if hi > lo {
            let at = |v: f64| y + h - (v - lo) / (hi - lo) * h;
            cr.fill_rect(bx, at(v.max(0.0)), slot * 0.8, (at(v.min(0.0)) - at(v.max(0.0))).max(0.5), c);
        }
    }
}

/// How wide a column must be to show all its text, in pixels.
pub fn fit_col(book: &Book, i: usize, c: u32) -> f64 {
    let s = &book.sheets[i];
    let mut w: f64 = 0.0;
    for r in (0..s.rows()).take(20_000) {
        let t = s.shown_in(r, c, &book.sheets);
        if !t.is_empty() && !s.merges.iter().any(|m| m[0] <= r && r <= m[2] && m[1] <= c && c <= m[3] && m[1] != m[3]) {
            w = w.max(pt(cell_layout(&t, &s.fmt_of(r, c)).size().0));
        }
    }
    if w == 0.0 { COL_W } else { (w + 10.0).clamp(20.0, 700.0) }
}
