//! Tables on slides: rows that grow with their text, cells over several rows and columns, fills and lines.

use crate::ink::Ink;
use crate::slide::set_paint;
use crate::{pics, slide_text};
use cairo::Context;
use documents_core::slides::model::{SCell, SShape, STable};
use documents_core::slides::paint as rules;

/// The text of a cell as a shape that holds it.
fn holder(c: &SCell) -> SShape {
    SShape { lines: c.lines.clone(), insets: c.insets.to_vec(), anchor: c.anchor, text_turn: c.text_turn, text_fit: 0, ..Default::default() }
}

/// Where the columns and rows start, in points, with the end of the table last. A row is as high as its highest text needs.
fn places(t: &STable, w: f64) -> (Vec<f64>, Vec<f64>) {
    let sum: f64 = t.cols.iter().map(|c| f64::from(*c)).sum();
    let k = if sum > 0.0 { 1.0 } else { w / t.cols.len().max(1) as f64 };
    let mut xs = vec![0.0];
    t.cols.iter().for_each(|c| xs.push(xs[xs.len() - 1] + if sum > 0.0 { f64::from(*c) } else { k }));
    let mut high: Vec<f64> = t.rows.iter().map(|r| f64::from(*r)).collect();
    // Cells of one row first, then the ones that cover more: only what is missing goes to their last row.
    for many in [false, true] {
        for (r, row) in t.cells.iter().enumerate() {
            for (c, cell) in row.iter().enumerate().filter(|x| x.1.span != (0, 0) && (x.1.span.1 > 1) == many) {
                if cell.lines.is_empty() || cell.text_turn != 0.0 {
                    continue;
                }
                let cw = xs[(c + cell.span.0).min(xs.len() - 1)] - xs[c];
                let sh = SShape { anchor: 0, ..holder(cell) };
                let need = slide_text::text_lines(&sh, cw, 1000.0).last().map_or(0.0, |l| l.y - l.dy + l.h) + f64::from(cell.insets[3]);
                let last = (r + cell.span.1).min(high.len()) - 1;
                let have: f64 = high[r..=last].iter().sum();
                if need > have {
                    high[last] += need - have;
                }
            }
        }
    }
    let mut ys = vec![0.0];
    high.iter().for_each(|h| ys.push(ys[ys.len() - 1] + h));
    (xs, ys)
}

/// Draws a table in a shape that is `w` pixels wide, `k` pixels a point.
pub fn table(cr: &Context, t: &STable, w: f64, k: f64, dark: bool) {
    if t.cells.is_empty() || t.cols.is_empty() {
        return;
    }
    let (xs, ys) = places(t, w / k);
    let wide = xs[xs.len() - 1];
    cr.saved(|cr| {
        cr.scale(k, k);
        let place = |r: usize, c: usize, cell: &SCell| {
            let (x0, x1) = (xs[c], xs[(c + cell.span.0).min(xs.len() - 1)]);
            let (y0, y1) = (ys[r], ys[(r + cell.span.1).min(ys.len() - 1)]);
            if t.rtl { (wide - x1, y0, x1 - x0, y1 - y0) } else { (x0, y0, x1 - x0, y1 - y0) }
        };
        let cells = || t.cells.iter().enumerate().flat_map(|(r, row)| row.iter().enumerate().map(move |(c, cell)| (r, c, cell))).filter(|x| x.2.span != (0, 0));
        if let Some(f) = &t.back {
            if set_paint(cr, f, wide, ys[ys.len() - 1], 0).is_some() {
                cr.rectangle(0.0, 0.0, wide, ys[ys.len() - 1]);
                let _ = cr.fill();
            }
        }
        for (r, c, cell) in cells() {
            let (x, y, w, h) = place(r, c, cell);
            let mut under = None;
            cr.saved(|cr| {
                cr.translate(x, y);
                if let Some(f) = &cell.fill {
                    under = set_paint(cr, f, w, h, 0);
                    if under.is_some() {
                        cr.rectangle(0.0, 0.0, w, h);
                        let _ = cr.fill();
                    }
                }
                if let Some(s) = cell.image.as_ref().and_then(|i| pics::get(&i.bytes)) {
                    pics::draw(cr, &s, 0.0, 0.0, w, h, pics::Crop::default(), 1.0);
                }
                let light = under.filter(|c| c >> 24 > 0x80).map_or(dark, |c| crate::ink::luminance(c) < 0.4);
                slide_text::text(cr, &holder(cell), w, h, 1.0, light);
            });
        }
        for (r, c, cell) in cells() {
            let (x, y, w, h) = place(r, c, cell);
            let (left, right) = if t.rtl { (1, 0) } else { (0, 1) };
            for (i, (x0, y0, x1, y1)) in [(left, (x, y, x, y + h)), (right, (x + w, y, x + w, y + h)), (2, (x, y, x + w, y)), (3, (x, y + h, x + w, y + h))] {
                let Some(e) = &cell.edges[i] else { continue };
                let (Some(color), width) = (e.color, f64::from(e.width_pt)) else { continue };
                let dash: Vec<f64> = rules::dash_pattern(e.dash).into_iter().map(|v| f64::from(v) * width).collect();
                cr.set_dash(&dash, 0.0);
                cr.set_line_cap(if dash.is_empty() { cairo::LineCap::Square } else { cairo::LineCap::Butt });
                cr.set_line_width(width);
                cr.color(color);
                cr.move_to(x0, y0);
                cr.line_to(x1, y1);
                let _ = cr.stroke();
            }
        }
        cr.set_dash(&[], 0.0);
        cr.set_line_cap(cairo::LineCap::Butt);
    });
}
