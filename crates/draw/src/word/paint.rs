//! Draws the pages of a document.

use super::block::{BlockKind, BoxLay, ParaLay, PicLay, TableLay};
use super::flow::{DocLayout, Item};
use crate::fonts;
use crate::ink::Ink;
use crate::pics;
use cairo::Context;
use documents_core::doc::{hf, notes, Doc, HfArt};

fn paragraph(cr: &Context, p: &ParaLay, first: usize, end: usize, x: f64, y: f64) {
    let top = p.lines[first].top;
    for l in &p.lines[first..end] {
        let ly = y + l.top - top;
        cr.color(p.ink);
        cr.move_to(x + p.x + l.x, ly + l.base);
        pangocairo::functions::show_layout_line(cr, &l.line);
        for (s, e, size, c) in &p.double_strikes {
            let (s, e) = ((*s).max(l.start), (*e).min(l.start + l.len));
            if s < e {
                let (a, b) = (fonts::pt(l.line.index_to_x(s as i32, false)), fonts::pt(l.line.index_to_x(e as i32, false)));
                for up in [0.38, 0.22] {
                    let sy = ly + l.base - size * up;
                    cr.segment(x + p.x + l.x + a.min(b), sy, x + p.x + l.x + a.max(b), sy, (size * 0.05).max(0.4), *c);
                }
            }
        }
    }
    if first == 0 {
        let base = p.lines.first().map_or(0.0, |l| l.base);
        cr.color(p.ink);
        if let Some((l, lx)) = &p.label {
            cr.move_to(x + lx, y + base - fonts::pt(l.baseline()));
            pangocairo::functions::show_layout(cr, l);
        }
        if let Some((_, s, mx, w, h)) = &p.mark {
            let line_h = p.lines.first().map_or(0.0, |l| l.height);
            pics::draw(cr, s, x + mx, y + (line_h - h) / 2.0, *w, *h, pics::Crop::default(), 1.0);
        }
    }
    if p.rule != 0 && end == p.lines.len() {
        let ry = y + p.height - top + 3.0;
        cr.segment(x, ry, x + p.x + fonts::pt(p.layout.width()), ry, 0.75, p.rule);
    }
}

fn picture(cr: &Context, p: &PicLay, x: f64, y: f64) {
    let Some(s) = &p.surface else {
        // A picture that cannot be read shows its place.
        cr.fill_rect(x, y, p.w, p.h, 0xFFF0_EEE9);
        cr.frame_rect(x + 0.5, y + 0.5, p.w - 1.0, p.h - 1.0, 1.0, 0xFFB5_AFA3);
        cr.segment(x, y, x + p.w, y + p.h, 0.75, 0xFFB5_AFA3);
        cr.segment(x + p.w, y, x, y + p.h, 0.75, 0xFFB5_AFA3);
        return;
    };
    if p.rotation.rem_euclid(360) == 0 {
        return pics::draw(cr, s, x, y, p.w, p.h, p.crop, 1.0);
    }
    cr.saved(|cr| {
        cr.translate(x + p.w / 2.0, y + p.h / 2.0);
        cr.rotate(f64::from(p.rotation).to_radians());
        let (w, h) = if p.rotation.rem_euclid(180) == 90 { (p.h, p.w) } else { (p.w, p.h) };
        pics::draw(cr, s, -w / 2.0, -h / 2.0, w, h, p.crop, 1.0);
    });
}

fn text_box(cr: &Context, b: &BoxLay, x: f64, y: f64) {
    let outline = |cr: &Context| match b.shape {
        1 => cr.round_rect(x, y, b.w, b.h, 10.0),
        2 => cr.saved(|cr| {
            cr.translate(x + b.w / 2.0, y + b.h / 2.0);
            cr.scale(b.w / 2.0, b.h / 2.0);
            cr.new_path();
            cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
        }),
        _ => cr.rectangle(x, y, b.w, b.h),
    };
    if b.fill >> 24 != 0 {
        outline(cr);
        cr.color(b.fill);
        let _ = cr.fill();
    }
    outline(cr);
    cr.color(0xFF60_5C54);
    cr.set_line_width(0.75);
    let _ = cr.stroke();
    cr.color(if b.fill >> 24 != 0 && crate::ink::luminance(b.fill) < 0.4 { 0xFFFF_FFFF } else { 0xFF00_0000 });
    cr.text(x + 10.0, y + 10.0, &b.text);
}

fn blocks(cr: &Context, list: &[super::Block], x: f64, y: f64) {
    for b in list {
        match &b.kind {
            BlockKind::Text(p) => paragraph(cr, p, 0, p.lines.len(), x, y + b.y),
            BlockKind::Picture(p) => picture(cr, p, x + p.x, y + b.y),
            BlockKind::Box(t) => text_box(cr, t, x + t.x, y + b.y),
            BlockKind::Table(t) => {
                for r in 0..t.rows() {
                    row(cr, t, r, x, y + b.y + t.ys[r], 0.0, t.ys[r + 1] - t.ys[r]);
                }
            }
        }
    }
}

/// One row, or the piece of it from `from` with the height `h`. A merged cell draws its content with its first row.
fn row(cr: &Context, t: &TableLay, r: usize, x: f64, y: f64, from: f64, h: f64) {
    for c in 0..t.xs.len() - 1 {
        if let Some(k) = t.at(r, c).filter(|k| k.c == c) {
            cr.fill_rect(x + k.x, y, k.w, h, k.shade);
        }
    }
    for k in t.cells.iter().filter(|k| k.r == r) {
        cr.saved(|cr| {
            if k.rs == 1 {
                // Text wider than its cell (a long word in a thin column) stays in the cell.
                cr.rectangle(x + k.x, y - 0.5, k.w, h + 1.0);
                cr.clip();
            }
            blocks(cr, &k.blocks, x + k.x + t.pad, y - from + t.content_y(k));
        });
    }
    let last_row = r + 1 == t.rows();
    let cols = t.xs.len() - 1;
    let own = t.lines.len() == 6;
    let edge = |i: usize| -> (f64, u32) {
        if !t.borders {
            return (0.0, 0);
        }
        if own {
            let e = t.lines[i];
            return (f64::from(e.width.clamp(0.0, 12.0)), if e.color != 0 { e.color as u32 } else { 0xFF00_0000 });
        }
        (if t.border_style == 1 { 1.5 } else { 0.5 }, 0xFF00_0000)
    };
    let dash = |cr: &Context| match t.border_style {
        2 => cr.set_dash(&[4.0, 3.0], 0.0),
        3 => cr.set_dash(&[1.0, 2.0], 0.0),
        _ => {}
    };
    let line = |x0: f64, y0: f64, x1: f64, y1: f64, i: usize| {
        let (w, c) = edge(i);
        if w > 0.0 {
            cr.saved(|cr| {
                dash(cr);
                cr.segment(x0, y0, x1, y1, w, c);
            });
        }
    };
    let bottom = y + h;
    let ends = (from + h - (t.ys[r + 1] - t.ys[r])).abs() < 0.5;
    for k in t.cells.iter().filter(|k| (k.r..k.r + k.rs).contains(&r)) {
        let (x0, x1) = (x + k.x, x + k.x + k.w);
        if k.r == r {
            line(x0, y, x1, y, if r == 0 { 0 } else { 4 });
        }
        line(x0, y, x0, bottom, if k.c == 0 { 1 } else { 5 });
        if k.c + k.cs == cols {
            line(x1, y, x1, bottom, 3);
        }
        if last_row || !ends {
            line(x0, bottom, x1, bottom, if last_row { 2 } else { 4 });
        }
    }
}

fn header_footer(cr: &Context, doc: &Doc, l: &DocLayout, text: &str, art: Option<&HfArt>, header: bool, page: usize) {
    let pg = l.setup(page);
    let (w, h) = l.size(page);
    let pic = art.and_then(|a| a.pic.as_ref());
    let rule = art.and_then(|a| documents_core::slides::theme::parse_hex(&a.rule));
    if text.trim().is_empty() && pic.is_none() && rule.is_none() {
        return;
    }
    let body = doc.looks.body();
    let own = art.filter(|a| !a.font.is_empty());
    let size = art.map_or(0.0, |a| f64::from(a.size));
    let size = if size > 0.0 { size.clamp(4.0, 72.0) } else { 9.0 };
    let d = fonts::desc(Some(own.map_or(body.font.as_str(), |a| a.font.as_str())), size, false, false);
    let color = art.and_then(|a| documents_core::slides::theme::parse_hex(&a.color)).unwrap_or(0xFF55_5555);
    let text = text.replace(notes::PAGES, &l.pages.len().to_string()).replace(notes::PAGE, &(page + 1).to_string());
    let lines: Vec<&str> = text.split('\n').collect();
    let step = size * 1.25;
    let (left, right) = (f64::from(pg.left), w - f64::from(pg.right));
    let first_base = if header { f64::from(pg.top) / 2.0 + 3.0 } else { h - f64::from(pg.bottom) / 2.0 - (lines.len() - 1) as f64 * step + 3.0 };
    let surface = pic.and_then(|p| pics::get(&p.bytes));
    let (pw, ph) = match (pic, &surface) {
        (Some(p), Some(s)) => {
            let pw = (f64::from(p.frac) * f64::from(pg.text_width())).clamp(4.0, f64::from(pg.text_width()));
            (pw, pw * f64::from(s.height()) / f64::from(s.width().max(1)))
        }
        _ => (0.0, 0.0),
    };
    let slot = art.map_or(0, |a| a.slot);
    for (i, s) in lines.iter().enumerate() {
        let base = first_base + i as f64 * step;
        let parts = notes::tab_parts(s);
        for (k, t) in parts.iter().enumerate() {
            let lay = fonts::layout(t, &d);
            let tw = fonts::size(&lay).0;
            let gap = if i == 0 && slot == k as i32 && pw > 0.0 { pw + 4.0 } else { 0.0 };
            let x = match k { 0 => left, 1 => (w - tw - gap) / 2.0, _ => right - tw - gap };
            if gap > 0.0 {
                if let Some(s) = &surface {
                    pics::draw(cr, s, x, base - 3.0 - ph / 2.0, pw, ph, pics::Crop::default(), 1.0);
                }
            }
            if !t.is_empty() {
                cr.color(color);
                cr.text(x + gap, base - fonts::pt(lay.baseline()), &lay);
            }
        }
    }
    if let Some(c) = rule {
        let y = if header { first_base + (lines.len() - 1) as f64 * step + (ph / 2.0).max(6.0) } else { first_base - step.max(ph) + 1.0 };
        cr.segment(left, y, right, y, 0.5, c);
    }
}

fn watermark(cr: &Context, text: &str, w: f64, h: f64) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let probe = fonts::size(&fonts::layout(text, &fonts::desc(Some("Arial"), 100.0, true, false))).0.max(1.0);
    let size = (100.0 * w.hypot(h) * 0.7 / probe).clamp(24.0, 160.0);
    let l = fonts::layout(text, &fonts::desc(Some("Arial"), size, true, false));
    let (tw, th) = fonts::size(&l);
    cr.saved(|cr| {
        cr.translate(w / 2.0, h / 2.0);
        cr.rotate(-(h / w).atan());
        cr.color(0x4088_8888);
        cr.text(-tw / 2.0, -th / 2.0, &l);
    });
}

/// Draws page `n` (from 0) with its top left corner at (0, 0), one unit for each point.
pub fn page(cr: &Context, doc: &Doc, l: &DocLayout, n: usize) {
    let Some(page) = l.pages.get(n) else { return };
    let (setup, (w, h)) = (&page.setup, l.size(n));
    cr.fill_rect(0.0, 0.0, w, h, if setup.color != 0 { setup.color as u32 | 0xFF00_0000 } else { 0xFFFF_FFFF });
    watermark(cr, &doc.watermark, w, h);
    let no = n as u32 + 1;
    let own = hf::kind_on_page(no, doc.first_page, doc.even_odd) == hf::DEFAULT;
    // A later section can have its own header and footer; an empty one goes on with the header of the document.
    let sec = page.section.checked_sub(1).and_then(|k| doc.sections.get(k));
    let pick = |s: Option<&String>, whole: &str| s.filter(|t| !t.is_empty()).cloned().unwrap_or_else(|| whole.to_string());
    let head = pick(sec.map(|s| &s.header), hf::header_on(doc, no));
    let foot = pick(sec.map(|s| &s.footer), hf::footer_on(doc, no));
    header_footer(cr, doc, l, &head, own.then_some(&doc.header_art), true, n);
    header_footer(cr, doc, l, &foot, own.then_some(&doc.footer_art), false, n);
    for it in &page.items {
        match it {
            Item::Text { lay, first, end, x, y, number, .. } => {
                paragraph(cr, lay, *first, *end, *x, *y);
                if setup.line_numbers && *number > 0 {
                    let d = fonts::desc(Some("Arial"), 7.0, false, false);
                    let mut ly = *y;
                    for (k, line) in lay.lines[*first..*end].iter().enumerate() {
                        let n = number + k as u32;
                        if n.is_multiple_of(setup.line_step.max(1) as u32) {
                            let t = fonts::layout(&n.to_string(), &d);
                            cr.color(0xFF77_7777);
                            cr.text(x - 12.0 - fonts::size(&t).0, ly + line.base - fonts::pt(t.baseline()), &t);
                        }
                        ly += line.height;
                    }
                }
            }
            Item::Row { lay, row: r, x, y, from, h, .. } => row(cr, lay, *r, *x, *y, *from, *h),
            Item::Picture { lay, x, y, .. } => picture(cr, lay, x + lay.x, *y),
            Item::Box { lay, x, y, .. } => text_box(cr, lay, x + lay.x, *y),
            Item::Note { lay, x, y } => paragraph(cr, lay, 0, lay.lines.len(), *x, *y),
        }
    }
    if let Some(y) = page.notes_rule {
        let x = f64::from(setup.left);
        cr.segment(x, y, x + 144.0, y, 0.5, 0xFF00_0000);
    }
}
