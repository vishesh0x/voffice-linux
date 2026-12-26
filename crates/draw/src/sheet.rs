//! Draws a sheet: cells with their formats, borders, conditional formats, sparklines, notes, pictures and charts.
//! Lengths are pixels of 1/96 inch at 100 % zoom, as Excel counts them.

use crate::chart;
use crate::fonts::{self, pt, units};
use crate::ink::{mix, Ink};
use crate::pics;
use cairo::Context;
use documents_core::cell_look;
use documents_core::charts::KeptChart;
use documents_core::sheet_grid::{chart_box, font_px, picture_box, place_box, CellLook, CondLooks, Grid, View, COLS};
use documents_core::sheet_extra::TextLook;
use documents_core::slides::model::{Deck, SShape, SlideM};
use documents_core::{col_name, Book, Border, CellFmt, ChartSpec, Sheet, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// The colours of the parts that are the app's and not the file's.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub grid: u32,
    pub head: u32,
    pub head_ink: u32,
    pub head_line: u32,
    pub frozen: u32,
    /// It goes on paper: what is only for the screen stays away.
    pub paper: bool,
}

impl Look {
    pub const PRINT: Look = Look { grid: 0xFF80_8080, head: 0xFFF0_EEE9, head_ink: 0xFF5C_5850, head_line: 0xFFC9_C3B6, frozen: 0xFF8C_877D, paper: true };
}

const INK: u32 = 0xFF1A_1917;
const NEGATIVE: u32 = 0xFFC0_0000;

/// A text in the look of a cell; the format is one of `Sheet::drawn`. `runs`: the looks of parts of the text, with their ends.
fn cell_layout(text: &str, f: &CellFmt, strike: bool, runs: &[(usize, TextLook)]) -> pango::Layout {
    let look = cell_look::look(f.look);
    let font = look.as_ref().and_then(|l| l.font_name()).unwrap_or("Calibri");
    let raised = look.as_ref().map_or(0, |l| l.raised());
    let size = |px: f64, raised: i8| if raised == 0 { px } else { px * 0.65 };
    let l = fonts::layout(text, &fonts::desc(Some(font), size(font_px(f), raised), f.bold, f.italic));
    if !f.underline && !strike && raised == 0 && runs.is_empty() {
        return l;
    }
    let a = fonts::no_hyphens();
    let put = |mut x: pango::Attribute, from: usize, to: usize| {
        x.set_start_index(from as u32);
        x.set_end_index(to as u32);
        a.insert(x);
    };
    let rise = |px: f64, raised: i8| pango::AttrInt::new_rise(units(px * if raised > 0 { 0.35 } else { -0.15 }));
    let double = look.as_ref().is_some_and(|l| l.double_underline());
    let line = if double { pango::Underline::Double } else { pango::Underline::SingleLine };
    let mut from = 0;
    for (to, r) in runs.iter().filter(|r| r.0 <= text.len()) {
        let px = if r.size > 0 { font_px(&CellFmt { size: r.size, ..*f }) } else { font_px(f) };
        put(pango::AttrFontDesc::new(&fonts::desc(Some(r.font.as_deref().unwrap_or(font)), size(px, r.raised), r.bold, r.italic)).into(), from, *to);
        if r.underline {
            put(pango::AttrInt::new_underline(pango::Underline::SingleLine).into(), from, *to);
        }
        if r.strike {
            put(pango::AttrInt::new_strikethrough(true).into(), from, *to);
        }
        if r.raised != 0 {
            put(rise(px, r.raised).into(), from, *to);
        }
        if r.color != 0 {
            let c = |s: u32| ((r.color >> s) & 255) as u16 * 257;
            put(pango::AttrColor::new_foreground(c(16), c(8), c(0)).into(), from, *to);
        }
        from = *to;
    }
    if runs.is_empty() {
        if f.underline {
            put(pango::AttrInt::new_underline(line).into(), 0, text.len());
        }
        if strike {
            put(pango::AttrInt::new_strikethrough(true).into(), 0, text.len());
        }
        if raised != 0 {
            put(rise(font_px(f), raised).into(), 0, text.len());
        }
    }
    l.set_attributes(Some(&a));
    l
}

/// The runs of a text with formats in it: the end of each and its look. A run without a look has the one of the cell.
fn runs(s: &Sheet, r: u32, c: u32, f: &CellFmt, strike: bool) -> Vec<(usize, TextLook)> {
    let Some(rich) = s.rich_at(r, c) else { return Vec::new() };
    let mut end = 0;
    rich.runs
        .iter()
        .map(|(t, l)| {
            end += t.len();
            (end, l.clone().unwrap_or(TextLook { bold: f.bold, italic: f.italic, underline: f.underline, strike, ..Default::default() }))
        })
        .collect()
}

/// The size of a text in the look of a cell, for the core's arithmetic of sheets.
pub fn measure(t: &str, f: &CellFmt, wrap: Option<f64>) -> (f64, f64) {
    let l = cell_layout(t, f, false, &[]);
    if let Some(w) = wrap {
        l.set_width(units(w));
        l.set_wrap(pango::WrapMode::WordChar);
        return fonts::size(&l);
    }
    (pt(l.size().0), pt(l.size().1))
}

/// The sizes of the rows and columns of a sheet, with rows that grow with their text.
pub fn grid(s: &Sheet) -> Grid {
    Grid::of(s, &mut measure)
}

/// Keeps what is slow to make between two drawings: text layouts, and the numbers behind conditional formats.
#[derive(Default)]
pub struct Painter {
    layouts: HashMap<u64, (pango::Layout, bool)>,
    looks: CondLooks,
}

impl Painter {
    /// Call after a change of cells or formats.
    pub fn changed(&mut self) {
        self.looks.clear();
    }

    fn text(&mut self, t: &str, f: &CellFmt, strike: bool, width: Option<f64>) -> pango::Layout {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (t, f.bold, f.italic, f.underline, f.size, f.look, strike, width.map(units)).hash(&mut h);
        let e = self.layouts.entry(h.finish()).or_insert_with(|| {
            let l = cell_layout(t, f, strike, &[]);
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
                // On paper the lines round the first cells show in full.
                let out = if look.paper { 1.5 } else { 0.0 };
                cr.rectangle(x0 - out, y0 - out, w + 2.0 * out, h + 2.0 * out);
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
        // On paper the row and the column after the part stay away.
        let less = if look.paper { 0.01 } else { 0.0 };
        let (r0, r1) = (g.rows.at(y), g.rows.at(y + h - less));
        let (c0, c1) = (g.cols.at(x), g.cols.at(x + w - less));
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
        let mut diagonals = Vec::new();
        for (r, c, cx, cy, cw, ch) in list {
            let used = r < has_rows && c < has_cols;
            let value = if used { s.value_in(r, c, &book.sheets) } else { Value::Text(String::new()) };
            let shown = if used { s.shown_in(r, c, &book.sheets) } else { String::new() };
            let mut k = self.looks.look(book, i, r, c, &value, &shown);
            k.fmt = s.drawn(k.fmt);
            if let Some((down, up, b)) = cell_look::look(k.fmt.look).and_then(|l| l.diagonal()) {
                diagonals.push((cx, cy, cw, ch, down, up, b));
            }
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
        for (cx, cy, cw, ch, down, up, b) in diagonals {
            let (width, ink) = (if b.style == 3 { 3.0 } else if b.style == 2 { 2.0 } else { 1.0 }, if b.color != 0 { b.color | 0xFF00_0000 } else { 0xFF00_0000 });
            if down {
                cr.segment(cx, cy, cx + cw, cy + ch, width, ink);
            }
            if up {
                cr.segment(cx, cy + ch, cx + cw, cy, width, ink);
            }
        }
        for (cx, cy, cw, ch, b) in lines {
            borders(cr, (cx, cy, cw, ch), &b, if look.paper { 0.0 } else { 0.5 });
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
        // Objects over the cells: a shape goes over the pictures and the charts that the file has before it.
        let seen = |b: (f64, f64, f64, f64)| b.0 < x + w && b.0 + b.2 > x && b.1 < y + h && b.1 + b.3 > y;
        let (mut pics, mut charts) = (0, 0);
        for k in 0..=s.objects.len() {
            let shape = s.objects.get(k);
            let (p1, c1) = shape.map_or((usize::MAX, usize::MAX), |s| s.over);
            while pics < s.pictures.len().min(p1) {
                let p = &s.pictures[pics];
                pics += 1;
                let b = picture_box(g, p);
                if let Some(surface) = Some(b).filter(|b| seen(*b)).and_then(|_| pics::get(&p.data)) {
                    pics::draw(cr, &surface, b.0, b.1, b.2, b.3, pics::Crop::default(), 1.0);
                }
            }
            while charts < s.chart_count().min(c1) {
                let k = charts;
                charts += 1;
                let b = chart_box(g, s, k);
                if !seen(b) {
                    continue;
                }
                match s.charts.get(k) {
                    Some(spec) => sheet_chart(cr, book, i, spec, b),
                    None => kept_chart(cr, book, i, &s.kept_charts[k - s.charts.len()], b),
                }
            }
            if let Some(o) = shape.filter(|o| !(look.paper && o.screen_only)) {
                let b = place_box(g, &o.place);
                // Turned shapes can go over their box.
                let more = b.2.max(b.3);
                if seen((b.0 - more, b.1 - more, b.2 + 2.0 * more, b.3 + 2.0 * more)) {
                    if !o.shapes.is_empty() {
                        objects(cr, &o.shapes, b);
                    } else if o.shows() {
                        control(cr, &o.name, b);
                    }
                }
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
        if shown.is_empty() || k.alone {
            return;
        }
        let more = cell_look::look(f.look);
        let how = more.as_ref().and_then(|l| l.horizontal()).filter(|_| f.align == 0 || f.align == 2);
        let number = matches!(value, Value::Number(_));
        let align = match f.align {
            1..=3 => f.align,
            _ => match value { Value::Number(_) => 3, Value::Bool(_) => 2, _ if shown.starts_with('#') && s.raw(r, c).starts_with('=') => 2, _ => 1 },
        };
        // An indent is about three spaces of the usual font.
        let indent = more.as_ref().map_or(0.0, |l| f64::from(l.indent())) * documents_core::sheet_grid::digit_px(s) * 1.3;
        let right = if align == 3 { 4.0 + indent } else { 4.0 };
        if align == 1 {
            left += indent;
        }
        let room = w - left - right;
        let justify = matches!(how, Some("justify" | "distributed"));
        let wrap = f.wrap || shown.contains('\n') || justify;
        let runs = runs(s, r, c, f, k.strike);
        let mut l = if runs.is_empty() {
            self.text(shown, f, k.strike, wrap.then_some(room.max(4.0)))
        } else {
            let l = cell_layout(shown, f, k.strike, &runs);
            if wrap {
                l.set_width(units(room.max(4.0)));
                l.set_wrap(pango::WrapMode::WordChar);
            } else {
                l.set_single_paragraph_mode(true);
            }
            l
        };
        l.set_justify(justify);
        if how == Some("fill") && !number {
            // The text again and again, as often as it fits.
            let one = fonts::size(&l).0.max(1.0);
            let n = ((room / one).floor() as usize).clamp(1, 255);
            l = self.text(&shown.repeat(n), f, k.strike, None);
        }
        let (mut tw, mut th) = fonts::size(&l);
        if f.shrink && !wrap && tw > room && room > 2.0 {
            let small = CellFmt { size: ((f64::from(f.size) * room / tw).floor().max(4.0)) as u16, ..*f };
            l = self.text(shown, &small, k.strike, None);
            (tw, th) = fonts::size(&l);
        }
        // Numbers that do not fit show #### (a cut number would be a wrong number). When only a little is missing, the
        // number gets narrower: the program that made the file has other widths for the letters.
        let mut narrow = 1.0;
        if number && !wrap && f.rotation == 0 && tw > w - 1.0 && f.num == 0 && !s.num_fmt_text.contains_key(&(r, c)) {
            if let Value::Number(v) = value {
                let fits = |t: &str| fonts::size(&self.text(t, f, k.strike, None)).0 <= w - 1.0;
                if let Some(t) = documents_core::numfmt::fmt_narrow(*v, fits) {
                    l = self.text(&t, f, k.strike, None);
                    (tw, th) = fonts::size(&l);
                }
            }
        }
        if number && !wrap && f.rotation == 0 && tw > w - 1.0 {
            if tw * 0.9 <= w - 1.0 {
                narrow = (w - 1.0) / tw;
                tw *= narrow;
            } else {
                let one = fonts::size(&self.text("#", f, false, None)).0.max(1.0);
                l = self.text(&"#".repeat(((room / one) as usize).clamp(1, 255)), f, false, None);
                (tw, th) = fonts::size(&l);
            }
        }
        l.set_alignment(match align { 2 => pango::Alignment::Center, 3 => pango::Alignment::Right, _ => pango::Alignment::Left });
        let mut span = w;
        if how == Some("centerContinuous") {
            // In the middle of this cell and of the empty ones after it that have the same setting.
            let mut n = c + 1;
            while n < COLS && s.raw(r, n).is_empty() && cell_look::look(s.fmt_of(r, n).look).is_some_and(|l| l.horizontal() == Some("centerContinuous")) {
                span += g.cols.size(n);
                n += 1;
            }
        }
        let tx = if wrap { x + left } else { match align { 2 => x + (span - tw) / 2.0, 3 => (x + w - right - tw).max(x + 0.5 - (tw - w).max(0.0)), _ => x + left } };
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
                0 if narrow < 1.0 => {
                    cr.translate(tx, ty);
                    cr.scale(narrow, 1.0);
                    cr.text(0.0, 0.0, &l);
                }
                0 => cr.text(tx, ty, &l),
                255 => {
                    // Letters under each other.
                    let t: Vec<String> = shown.chars().map(|c| c.to_string()).collect();
                    let v = self.text(&t.join("\n"), f, k.strike, Some(room.max(4.0)));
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

/// A button or another control of which the file gives only the words.
fn control(cr: &Context, words: &str, (x, y, w, h): (f64, f64, f64, f64)) {
    cr.fill_rect(x, y, w, h, 0xFFF3_F1EC);
    cr.frame_rect(x, y, w, h, 1.0, 0xFFB5_AFA3);
    let l = fonts::one_line(words, &fonts::desc(Some("Calibri"), 13.0, false, false), (w - 8.0).max(1.0));
    let (tw, th) = fonts::size(&l);
    cr.color(INK);
    cr.text(x + ((w - tw) / 2.0).max(4.0), y + (h - th) / 2.0, &l);
}

/// The shapes of an object in its box, in sheet pixels.
fn objects(cr: &Context, parts: &[SShape], (x, y, w, h): (f64, f64, f64, f64)) {
    // The sizes of text and lines in shapes are points.
    let k = 0.75;
    let deck = Deck { w_pt: (w * k) as f32, h_pt: (h * k) as f32, ..Default::default() };
    let slide = SlideM::default();
    cr.saved(|cr| {
        cr.translate(x, y);
        cr.scale(1.0 / k, 1.0 / k);
        for p in parts {
            crate::slide::shape(cr, &deck, &slide, p, w * k, h * k);
        }
    });
}

const CHART: chart::Style = chart::Style { ink: 0xFF59_5959, font: Some("Calibri"), size: Some(10.0), back: Some(0xFFFF_FFFF), frame: Some(0xFFC9_C3B6) };

fn sheet_chart(cr: &Context, book: &Book, i: usize, spec: &ChartSpec, (x, y, w, h): (f64, f64, f64, f64)) {
    // The values come from the whole workbook, so a chart over formulas that read other sheets is right too.
    let p = spec.plot(&book.sheets, i);
    let size = if spec.part.is_some() { CHART.size } else { None };
    in_points(cr, x, y, |cr| chart::draw(cr, &p, chart::Style { size, ..CHART }, 0.0, 0.0, w * 0.75, h * 0.75));
}

/// Draws with points in place of sheet pixels: the sizes of the text and the lines in a chart are points.
fn in_points(cr: &Context, x: f64, y: f64, f: impl FnOnce(&Context)) {
    cr.saved(|cr| {
        cr.translate(x, y);
        cr.scale(1.0 / 0.75, 1.0 / 0.75);
        f(cr);
    });
}

/// A chart that only the file knows. One of a kind that is not drawn shows that it is there.
fn kept_chart(cr: &Context, book: &Book, i: usize, c: &KeptChart, b: (f64, f64, f64, f64)) {
    if let Some(p) = c.plot(&book.sheets, i) {
        return in_points(cr, b.0, b.1, |cr| chart::draw(cr, &p, CHART, 0.0, 0.0, b.2 * 0.75, b.3 * 0.75));
    }
    let (x, y, w, h) = b;
    cr.fill_rect(x, y, w, h, 0xFFFF_FFFF);
    cr.frame_rect(x, y, w, h, 1.0, 0xFFC9_C3B6);
    let words = format!("{}{}This chart stays in the file as it is.\nVoffice cannot draw this type yet.", c.title, if c.title.is_empty() { "" } else { "\n" });
    let t = fonts::layout(&words, &fonts::desc(Some("Calibri"), 11.0, false, false));
    t.set_width(fonts::units((w - 16.0).max(20.0)));
    t.set_alignment(pango::Alignment::Center);
    cr.color(INK);
    cr.text(x + 8.0, y + ((h - fonts::size(&t).1) / 2.0).max(4.0), &t);
}

/// `off`: how far the lines are from the edges of the cell.
fn borders(cr: &Context, (x, y, w, h): (f64, f64, f64, f64), b: &[Border; 4], off: f64) {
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
    // On the screen a half pixel off, on the grid line of the cell.
    let (l, t, r, bt) = (x - off, y - off, x + w - off, y + h - off);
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
