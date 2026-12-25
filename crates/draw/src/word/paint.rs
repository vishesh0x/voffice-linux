//! Draws the pages of a document.

use super::block::{BlockKind, BoxLay, Env, Frame, ParaLay, PicLay, TableLay};
use super::flow::{DocLayout, Item};
use crate::fonts;
use crate::ink::Ink;
use crate::pics;
use cairo::Context;
use super::hf;
use documents_core::doc::geo::{Float, Geo, Rule, Spot, BOTTOM, LEFT, RIGHT, TOP};
use documents_core::doc::object::Object;
use documents_core::doc::{hf as kinds, notes, Doc, Edge, HfArt, PageSetup};

fn rule_line(cr: &Context, (x0, y0, x1, y1): (f64, f64, f64, f64), r: &Rule, ink: u32) {
    if r.width <= 0.0 {
        return;
    }
    let (w, c) = (f64::from(r.width), if r.color != 0 { r.color as u32 } else { ink });
    cr.saved(|cr| {
        match r.kind {
            2 => cr.set_dash(&[w * 4.0, w * 3.0], 0.0),
            3 => cr.set_dash(&[w, w * 1.5], 0.0),
            _ => {}
        }
        if r.kind == 1 {
            // Two lines with a space between them as wide as a line.
            let (dx, dy) = if y0 == y1 { (0.0, w) } else { (w, 0.0) };
            cr.segment(x0 - dx, y0 - dy, x1 - dx, y1 - dy, w, c);
            cr.segment(x0 + dx, y0 + dy, x1 + dx, y1 + dy, w, c);
        } else {
            cr.segment(x0, y0, x1, y1, w, c);
        }
    });
}

/// The colour and the lines around the lines of a paragraph that are on this page.
fn frame(cr: &Context, p: &ParaLay, f: &Frame, whole: (bool, bool), x: f64, y: f64, h: f64) {
    let half = |r: &Rule| f64::from(r.width) / 2.0;
    let (x0, x1) = (x + f.x0, x + f.x1);
    let y0 = y - if whole.0 { p.over } else { 0.0 };
    let y1 = y + h + if whole.1 { p.under + f.gap } else { 0.0 };
    cr.fill_rect(x0, y0, x1 - x0, y1 - y0, f.shade);
    let ink = p.ink;
    let (l, r) = (x0 - half(&f.rules[LEFT]), x1 + half(&f.rules[RIGHT]));
    if whole.0 {
        let ty = y0 + half(&f.rules[TOP]);
        rule_line(cr, (l, ty, r, ty), &f.rules[TOP], ink);
    }
    if whole.1 {
        let by = y1 - half(&f.rules[BOTTOM]);
        rule_line(cr, (l, by, r, by), &f.rules[BOTTOM], ink);
    }
    rule_line(cr, (x0, y0, x0, y1), &f.rules[LEFT], ink);
    rule_line(cr, (x1, y0, x1, y1), &f.rules[RIGHT], ink);
}

/// Fills the space of a tab with its character, on places that are the same for each line.
fn leader(cr: &Context, p: &ParaLay, x0: f64, x1: f64, base: f64, c: char) {
    let l = fonts::layout(&c.to_string(), &p.layout.font_description().unwrap_or_default());
    let step = fonts::size(&l).0.max(1.0);
    let mut x = (x0 / step).ceil() * step;
    let up = fonts::pt(l.baseline());
    while x + step <= x1 {
        cr.move_to(x, base - up);
        pangocairo::functions::show_layout(cr, &l);
        x += step;
    }
}

fn paragraph(cr: &Context, p: &ParaLay, first: usize, end: usize, x: f64, y: f64) {
    let top = p.lines[first].top;
    if let Some(f) = &p.frame {
        let h: f64 = p.lines[first..end].iter().map(|l| l.height).sum();
        frame(cr, p, f, (first == 0, end == p.lines.len()), x, y, h);
    }
    for (k, l) in p.lines.iter().enumerate().take(end).skip(first) {
        let ly = y + l.top - top;
        cr.color(p.ink);
        for (_, a, b, c) in p.leads.iter().filter(|q| q.0 == k) {
            leader(cr, p, x + p.x + l.x + a, x + p.x + l.x + b, ly + l.base, *c);
        }
        cr.move_to(x + p.x + l.x, ly + l.base);
        pangocairo::functions::show_layout_line(cr, &l.line);
        for (_, a, o, w, h) in p.objects.iter().filter(|q| q.0 == k) {
            object(cr, o, x + p.x + l.x + a, ly + l.base - h, *w, *h);
        }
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
            pics::draw(cr, s, x + mx, y + base - h, *w, *h, pics::Crop::default(), 1.0);
        }
    }
    if p.rule != 0 && end == p.lines.len() {
        let ry = y + p.height - top + 3.0;
        cr.segment(x, ry, x + p.x + fonts::pt(p.layout.width()), ry, 0.75, p.rule);
    }
}

/// A chart or another object of the file: the chart itself, else the picture that the file has of it, else a box with its name.
fn object(cr: &Context, o: &Object, x: f64, y: f64, w: f64, h: f64) {
    if let Some(c) = o.chart() {
        cr.saved(|cr| {
            cr.translate(x, y);
            crate::slide::chart_in(cr, &c, w, h, (w / f64::from(o.w.max(1.0))).clamp(0.1, 4.0), 0xFF40_4040);
        });
        return;
    }
    if let Some((im, s)) = o.picture.as_ref().and_then(|im| Some((im, pics::get(&im.bytes)?))) {
        let c = |v: f32| f64::from(v.clamp(0.0, 0.95));
        return pics::draw(cr, &s, x, y, w, h, pics::Crop { l: c(im.crop_l), t: c(im.crop_t), r: c(im.crop_r), b: c(im.crop_b) }, 1.0);
    }
    cr.fill_rect(x, y, w, h, 0xFFF4_F2EE);
    cr.frame_rect(x + 0.5, y + 0.5, (w - 1.0).max(0.5), (h - 1.0).max(0.5), 0.75, 0xFFB5_AFA3);
    if h < 14.0 || w < 30.0 {
        return;
    }
    let l = fonts::layout(&o.name, &fonts::desc(Some("Arial"), 9.0, false, false));
    l.set_width(fonts::units(w - 8.0));
    l.set_height(fonts::units(h - 4.0));
    l.set_ellipsize(pango::EllipsizeMode::End);
    l.set_alignment(pango::Alignment::Center);
    cr.color(0xFF60_5C54);
    cr.text(x + 4.0, y + ((h - fonts::size(&l).1) / 2.0).max(2.0), &l);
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
                    {
                        let h = t.ys[r + 1] - t.ys[r];
                        row(cr, t, r, (x, y + b.y + t.ys[r]), (0.0, h), (0.0, h), false);
                    }
                }
            }
        }
    }
}

/// One row, or the piece of it from `from` with the height `h` that shows the text `seen`. A merged cell draws its content with
/// its first row.
fn row(cr: &Context, t: &TableLay, r: usize, (x, y): (f64, f64), (from, h): (f64, f64), seen: (f64, f64), closes: bool) {
    let whole = seen.0 <= 0.0 && seen.1 >= t.ys[r + 1] - t.ys[r] - 0.5;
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
                if !whole {
                    // Lines of the other pieces do not reach into the space of the cell.
                    cr.rectangle(x + k.x, y - from + seen.0 - 0.5, k.w, seen.1 - seen.0 + 1.0);
                    cr.clip();
                }
            }
            blocks(cr, &k.blocks, x + k.x + k.pads[LEFT], y - from + t.content_y(k));
        });
    }
    let last_row = r + 1 == t.rows();
    let cols = t.xs.len() - 1;
    let own = t.lines.len() == 6;
    // The line of the table for a side: top, left, bottom, right, inside horizontal, inside vertical.
    let of_table = |i: usize| -> Edge {
        if !t.borders {
            return Edge::default();
        }
        if own {
            return Edge { width: t.lines[i].width.clamp(0.0, 12.0), color: t.lines[i].color };
        }
        Edge { width: if t.border_style == 1 { 1.5 } else { 0.5 }, color: 0 }
    };
    let dash = |cr: &Context| match t.border_style {
        2 => cr.set_dash(&[4.0, 3.0], 0.0),
        3 => cr.set_dash(&[1.0, 2.0], 0.0),
        _ => {}
    };
    let line = |x0: f64, y0: f64, x1: f64, y1: f64, e: Edge| {
        if e.width > 0.0 {
            cr.saved(|cr| {
                dash(cr);
                // Lines meet in the corners.
                let e2 = if y0 == y1 && of_table(1).width > 0.0 { f64::from(e.width) / 2.0 } else { 0.0 };
                cr.segment(x0 - e2, y0, x1 + e2, y1, f64::from(e.width), if e.color != 0 { e.color as u32 } else { 0xFF00_0000 });
            });
        }
    };
    // Two cells meet at a line: the line of a cell wins over that of the table, and the wider of two over the other.
    let side = |r: usize, c: usize, side: usize| t.at(r, c).and_then(|k| k.edges).and_then(|e| e[side]);
    let pick = |a: Option<Edge>, b: Option<Edge>, i: usize| match (a, b) {
        (Some(a), Some(b)) => if b.width > a.width { b } else { a },
        (Some(e), None) | (None, Some(e)) => e,
        _ => of_table(i),
    };
    let bottom = y + h;
    for k in t.cells.iter().filter(|k| (k.r..k.r + k.rs).contains(&r)) {
        let (x0, x1) = (x + k.x, x + k.x + k.w);
        if k.r == r || seen.0 > 0.0 {
            // Each column of the cell can have another cell over it.
            for c in k.c..k.c + k.cs {
                let over = if r > 0 { side(r - 1, c, BOTTOM) } else { None };
                line(x + t.xs[c], y, x + t.xs[c + 1], y, pick(side(r, c, TOP), over, if r == 0 { 0 } else { 4 }));
            }
        }
        let before = if k.c > 0 { side(r, k.c - 1, RIGHT) } else { None };
        line(x0, y, x0, bottom, pick(side(r, k.c, LEFT), before, if k.c == 0 { 1 } else { 5 }));
        if k.c + k.cs == cols {
            line(x1, y, x1, bottom, pick(side(r, k.c, RIGHT), None, 3));
        }
        if last_row || closes {
            line(x0, bottom, x1, bottom, pick(side(r, k.c, BOTTOM), None, if last_row { 2 } else { 4 }));
        }
    }
}

/// Pictures that a header puts on the page.
fn floats(cr: &Context, list: &[Float], setup: &PageSetup, behind: bool, y: f64) {
    let at = |s: &Spot, size: f32, page: f32, a: f32, b: f32, own: f64| -> f64 {
        let (from, to) = match s.from { 0 => (0.0, f64::from(page)), 1 => (f64::from(a), f64::from(page - b)), _ => (own, f64::from(page - b)) };
        let size = f64::from(size);
        match s.align { 1 => from, 2 => (from + to - size) / 2.0, 3 => to - size, _ => from + f64::from(s.by) }
    };
    for f in list.iter().filter(|f| f.behind == behind) {
        let Some(s) = pics::get(&f.pic.bytes) else { continue };
        let x = at(&f.x, f.w, setup.w, setup.left, setup.right, f64::from(setup.left));
        let y = at(&f.y, f.h, setup.h, setup.top, setup.bottom, y);
        let c = |v: f32| f64::from(v.clamp(0.0, 0.95));
        let crop = pics::Crop { l: c(f.pic.crop_l), t: c(f.pic.crop_t), r: c(f.pic.crop_r), b: c(f.pic.crop_b) };
        pics::draw(cr, &s, x, y, f64::from(f.w), f64::from(f.h), crop, 1.0);
    }
}

/// The kind of header that page `n` (from 0) shows.
fn kind_of(doc: &Doc, l: &DocLayout, n: usize) -> i32 {
    let section = |n: usize| l.pages.get(n).map(|p| p.section);
    let here = section(n).unwrap_or(0);
    kinds::kind_at(doc, n as u32 + 1, here, n.checked_sub(1).is_none_or(|k| section(k) != Some(here)))
}

/// A header or footer as the file has it. False when there is only its text.
fn full_header(cr: &Context, doc: &Doc, l: &DocLayout, footer: bool, page: usize, section: usize) -> bool {
    let Some(b) = hf::shown(doc, footer, kind_of(doc, l, page), section).body else { return false };
    let pg = l.setup(page);
    let env = Env { doc, show_changes: false, show_hidden: false };
    let (list, ps, h) = hf::lay_out(b, f64::from(pg.text_width()), env, page + 1, l.pages.len());
    let y = if footer { f64::from(pg.h - pg.foot_at) - h } else { f64::from(pg.head_at) };
    let x = f64::from(pg.left);
    let geo = |k: usize| -> Option<&Geo> { ps.get(k)?.geo.as_deref() };
    for behind in [true, false] {
        for b in &list {
            floats(cr, geo(b.para).map_or(&[], |g| &g.floats), pg, behind, y + b.y);
        }
        if behind {
            blocks(cr, &list, x, y);
            for b in &list {
                if let (BlockKind::Text(p), Some(g)) = (&b.kind, geo(b.para)) {
                    inline_pictures(cr, p, g, x, y + b.y);
                }
            }
        }
    }
    true
}

/// The pictures that stand in the text of a header.
fn inline_pictures(cr: &Context, p: &ParaLay, g: &Geo, x: f64, y: f64) {
    for (line, at, k, w, h) in &p.pics {
        let (Some(l), Some(pic)) = (p.lines.get(*line), g.pics.get(*k)) else { continue };
        let Some(s) = pics::get(&pic.pic.bytes) else { continue };
        let c = |v: f32| f64::from(v.clamp(0.0, 0.95));
        let crop = pics::Crop { l: c(pic.pic.crop_l), t: c(pic.pic.crop_t), r: c(pic.pic.crop_r), b: c(pic.pic.crop_b) };
        pics::draw(cr, &s, x + p.x + l.x + at, y + l.top + l.base - h, *w, *h, crop, 1.0);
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
    let kind = kind_of(doc, l, n);
    let own = kind == kinds::DEFAULT;
    for footer in [false, true] {
        if !full_header(cr, doc, l, footer, n, page.section) {
            let text = hf::shown(doc, footer, kind, page.section).text;
            let art = if footer { &doc.footer_art } else { &doc.header_art };
            header_footer(cr, doc, l, &text, own.then_some(art), !footer, n);
        }
    }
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
            Item::Row { lay, row: r, x, y, from, h, seen, closes, .. } => row(cr, lay, *r, (*x, *y), (*from, *h), *seen, *closes),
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
