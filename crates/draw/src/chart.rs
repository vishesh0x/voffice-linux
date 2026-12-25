//! Charts of sheets and slides. One drawing for both, so that a chart looks the same in each.

use crate::fonts;
use crate::ink::{rgba, Ink};
use cairo::Context;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Column,
    Bar,
    Line,
    Area,
    Pie,
    Doughnut,
}

/// How the series of one place stand: side by side, on each other, or on each other as parts of 100 %.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Stack {
    #[default]
    No,
    Sum,
    Percent,
}

impl Stack {
    /// The number that the core uses.
    pub fn of(n: u8) -> Stack {
        match n {
            1 => Stack::Sum,
            2 => Stack::Percent,
            _ => Stack::No,
        }
    }
}

/// Where each value starts and ends on the axis, series by series.
fn spans(series: &[(String, Vec<f64>)], stack: Stack, n: usize) -> Vec<Vec<(f64, f64)>> {
    if stack == Stack::No {
        return series.iter().map(|s| s.1.iter().map(|v| (0.0, *v)).collect()).collect();
    }
    let mut up = vec![0.0; n];
    let mut down = vec![0.0; n];
    let whole: Vec<f64> = (0..n).map(|i| series.iter().filter_map(|s| s.1.get(i)).filter(|v| v.is_finite()).map(|v| v.abs()).sum()).collect();
    let mut out = Vec::new();
    for (_, vals) in series {
        let one = |(i, v): (usize, &f64)| {
            let v = if !v.is_finite() { 0.0 } else if stack == Stack::Percent { if whole[i] > 0.0 { v / whole[i] * 100.0 } else { 0.0 } } else { *v };
            let e = if v < 0.0 { &mut down[i] } else { &mut up[i] };
            let from = *e;
            *e += v;
            (from, *e)
        };
        out.push(vals.iter().enumerate().map(one).collect());
    }
    out
}

pub struct Chart<'a> {
    pub kind: Kind,
    pub title: &'a str,
    pub categories: &'a [String],
    pub series: &'a [(String, Vec<f64>)],
    pub stack: Stack,
    /// The colours of the series (of the parts, for a pie); 0 or none is the usual colour.
    pub colors: &'a [u32],
    /// The colour of text and axes.
    pub ink: u32,
    pub font: Option<&'a str>,
}

/// The series colours that Office uses.
pub const COLORS: [u32; 6] = [0xFF44_72C4, 0xFFED_7D31, 0xFFA5_A5A5, 0xFFFF_C000, 0xFF5B_9BD5, 0xFF70_AD47];

impl Chart<'_> {
    fn color(&self, i: usize) -> u32 {
        self.colors.get(i).copied().filter(|c| *c != 0).unwrap_or_else(|| usual(i))
    }
}

fn usual(i: usize) -> u32 {
    COLORS[i % COLORS.len()]
}

/// Round steps for an axis: about `n` of them over the range.
pub fn ticks(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    let span = (hi - lo).max(f64::MIN_POSITIVE);
    if !span.is_finite() {
        return vec![lo, hi];
    }
    let raw = span / n.max(1) as f64;
    let p = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].into_iter().map(|k| k * p).find(|s| *s >= raw * 0.999).unwrap_or(10.0 * p);
    let (a, b) = ((lo / step).floor(), (hi / step).ceil());
    (0..=((b - a) as usize).min(50)).map(|i| (a + i as f64) * step).collect()
}

fn number(v: f64, step: f64) -> String {
    let a = v.abs();
    if a >= 1e9 {
        format!("{}B", documents_core::numfmt::fmt(v / 1e9))
    } else if a >= 1e6 {
        format!("{}M", documents_core::numfmt::fmt(v / 1e6))
    } else {
        let d = if step >= 1.0 { 0 } else { (-step.log10()).ceil().clamp(0.0, 8.0) as usize + usize::from((step * 10f64.powf((-step.log10()).ceil())).fract() > 0.01) };
        documents_core::numfmt::fixed(v, d)
    }
}

pub fn draw(cr: &Context, ch: &Chart, x: f64, y: f64, w: f64, h: f64) {
    if w < 10.0 || h < 10.0 {
        return;
    }
    let size = (h * 0.045).clamp(5.0, 14.0).min(w * 0.05).max(4.0);
    let d = fonts::desc(ch.font, size, false, false);
    let soft = (ch.ink & 0x00FF_FFFF) | 0x3000_0000;
    let pad = size * 0.8;
    let (mut top, mut bottom) = (y + pad, y + h - pad);
    if !ch.title.trim().is_empty() {
        let t = fonts::one_line(ch.title, &fonts::desc(ch.font, size * 1.35, true, false), w - 2.0 * pad);
        let (tw, th) = fonts::size(&t);
        cr.color(ch.ink);
        cr.text(x + (w - tw) / 2.0, top, &t);
        top += th + pad * 0.6;
    }
    let round = matches!(ch.kind, Kind::Pie | Kind::Doughnut);
    let names: Vec<&str> = if round { ch.categories.iter().map(String::as_str).collect() } else { ch.series.iter().map(|s| s.0.as_str()).collect() };
    if names.len() > 1 || round {
        // The legend goes on as many lines as it needs, but at most a third of the chart.
        let mut rows: Vec<Vec<(usize, pango::Layout, f64)>> = vec![Vec::new()];
        let mut used = 0.0;
        for (i, n) in names.iter().enumerate().take(24) {
            let l = fonts::one_line(n, &d, w * 0.4);
            let lw = fonts::size(&l).0 + size * 2.0;
            if used + lw > w - 2.0 * pad && used > 0.0 {
                rows.push(Vec::new());
                used = 0.0;
            }
            used += lw;
            if let Some(r) = rows.last_mut() {
                r.push((i, l, lw));
            }
        }
        let step = size * 1.5;
        rows.truncate(((h / 3.0 / step) as usize).max(1));
        let mut ly = bottom - rows.len() as f64 * step;
        bottom = ly - pad * 0.5;
        for r in rows {
            let mut lx = x + (w - r.iter().map(|e| e.2).sum::<f64>()) / 2.0;
            for (i, l, lw) in r {
                cr.fill_rect(lx, ly + size * 0.35, size * 0.7, size * 0.7, ch.color(i));
                cr.color(ch.ink);
                cr.text(lx + size, ly, &l);
                lx += lw;
            }
            ly += step;
        }
    }
    let n = ch.categories.len().max(ch.series.iter().map(|s| s.1.len()).max().unwrap_or(0));
    if n == 0 || ch.series.is_empty() || bottom - top < 8.0 {
        return;
    }
    if round {
        let vals = &ch.series[0].1;
        let sum: f64 = vals.iter().map(|v| v.abs()).filter(|v| v.is_finite()).sum();
        if sum <= 0.0 {
            return;
        }
        let r = ((bottom - top).min(w - 2.0 * pad) / 2.0).max(1.0);
        let (cx, cy) = (x + w / 2.0, top + (bottom - top) / 2.0);
        let mut a = -std::f64::consts::FRAC_PI_2;
        for (i, v) in vals.iter().enumerate().filter(|(_, v)| v.is_finite()) {
            let b = a + v.abs() / sum * std::f64::consts::TAU;
            cr.new_path();
            if ch.kind == Kind::Pie {
                cr.move_to(cx, cy);
                cr.arc(cx, cy, r, a, b);
            } else {
                cr.arc(cx, cy, r, a, b);
                cr.arc_negative(cx, cy, r * 0.55, b, a);
            }
            cr.close_path();
            cr.color(ch.color(i));
            let _ = cr.fill_preserve();
            // A thin gap between the parts, also for people who do not see the colours apart.
            cr.color(0xFFFF_FFFF);
            cr.set_line_width(if vals.len() > 1 { size * 0.12 } else { 0.0 });
            let _ = cr.stroke();
            a = b;
        }
        return;
    }
    let spans = spans(ch.series, if ch.kind == Kind::Line { Stack::No } else { ch.stack }, n);
    let all = || spans.iter().flatten().flat_map(|s| [s.0, s.1]).filter(|v| v.is_finite());
    // How many bars stand side by side.
    let beside = if ch.stack == Stack::No { ch.series.len() } else { 1 };
    let (hi, lo) = (all().fold(0.0f64, f64::max), all().fold(0.0f64, f64::min));
    let hi = if hi == lo { lo + 1.0 } else { hi };
    let bars = ch.kind == Kind::Bar;
    let tick = ticks(lo, hi, if bars { (w / (size * 7.0)) as usize } else { ((bottom - top) / (size * 2.6)) as usize }.clamp(2, 8));
    let step = tick.get(1).map_or(1.0, |t| t - tick[0]);
    let (lo, hi) = (tick[0], tick[tick.len() - 1]);
    let marks: Vec<pango::Layout> = tick.iter().map(|t| fonts::layout(&(number(*t, step) + if ch.stack == Stack::Percent && ch.kind != Kind::Line { " %" } else { "" }), &d)).collect();
    let cats: Vec<&str> = (0..n).map(|i| ch.categories.get(i).map_or("", String::as_str)).collect();
    if bars {
        let label_w = cats.iter().take(60).map(|c| fonts::size(&fonts::one_line(c, &d, w * 0.3)).0).fold(0.0, f64::max);
        let (left, right) = (x + pad + label_w + size * 0.6, x + w - pad * 2.0);
        bottom -= size * 1.6;
        let at = |v: f64| left + (v - lo) / (hi - lo) * (right - left);
        for (t, l) in tick.iter().zip(&marks) {
            cr.segment(at(*t), top, at(*t), bottom, 0.5, soft);
            cr.color(ch.ink);
            cr.text(at(*t) - fonts::size(l).0 / 2.0, bottom + size * 0.3, l);
        }
        let slot = (bottom - top) / n as f64;
        let bw = slot * 0.72 / beside as f64;
        for (si, vals) in spans.iter().enumerate() {
            for (i, v) in vals.iter().enumerate().filter(|(_, v)| v.1.is_finite()) {
                let (a, b) = (at(v.0.min(v.1)), at(v.0.max(v.1)));
                cr.fill_rect(a, top + slot * (i as f64 + 0.14) + bw * (si % beside) as f64, (b - a).max(0.3), bw * 0.94, ch.color(si));
            }
        }
        let every = ((size * 1.3 / slot).ceil() as usize).max(1);
        for (i, c) in cats.iter().enumerate().step_by(every) {
            let l = fonts::one_line(c, &d, w * 0.3);
            let (lw, lh) = fonts::size(&l);
            cr.color(ch.ink);
            cr.text(left - lw - size * 0.5, top + slot * (i as f64 + 0.5) - lh / 2.0, &l);
        }
        cr.segment(at(0.0), top, at(0.0), bottom, 0.75, ch.ink);
        return;
    }
    let mark_w = marks.iter().map(|l| fonts::size(l).0).fold(0.0, f64::max);
    let (left, right) = (x + pad + mark_w + size * 0.5, x + w - pad);
    bottom -= size * 1.7;
    let at = |v: f64| bottom - (v - lo) / (hi - lo) * (bottom - top);
    for (t, l) in tick.iter().zip(&marks) {
        let (lw, lh) = fonts::size(l);
        cr.segment(left, at(*t), right, at(*t), 0.5, soft);
        cr.color(ch.ink);
        cr.text(left - lw - size * 0.4, at(*t) - lh / 2.0, l);
    }
    let slot = (right - left) / n as f64;
    let mid = |i: usize| left + slot * (i as f64 + 0.5);
    for (si, vals) in spans.iter().enumerate() {
        let c = ch.color(si);
        match ch.kind {
            Kind::Column => {
                let bw = slot * 0.72 / beside as f64;
                for (i, v) in vals.iter().enumerate().filter(|(_, v)| v.1.is_finite()) {
                    let (a, b) = (at(v.0.max(v.1)), at(v.0.min(v.1)));
                    cr.fill_rect(left + slot * (i as f64 + 0.14) + bw * (si % beside) as f64, a, bw * 0.94, (b - a).max(0.3), c);
                }
            }
            _ => {
                let mut pen = false;
                cr.new_path();
                for (i, (_, v)) in vals.iter().enumerate() {
                    if !v.is_finite() {
                        pen = false;
                        continue;
                    }
                    if pen { cr.line_to(mid(i), at(*v)) } else { cr.move_to(mid(i), at(*v)) }
                    pen = true;
                }
                if ch.kind == Kind::Area && vals.len() > 1 {
                    if let Ok(line) = cr.copy_path() {
                        for (i, (from, _)) in vals.iter().enumerate().rev() {
                            cr.line_to(mid(i), at(*from));
                        }
                        cr.close_path();
                        let (r, g, b, _) = rgba(c);
                        cr.set_source_rgba(r, g, b, 0.45);
                        let _ = cr.fill();
                        cr.append_path(&line);
                    }
                }
                cr.color(c);
                cr.set_line_width(size * 0.2);
                cr.set_line_join(cairo::LineJoin::Round);
                let _ = cr.stroke();
                if ch.kind == Kind::Line && n <= 60 {
                    for (i, (_, v)) in vals.iter().enumerate().filter(|(_, v)| v.1.is_finite()) {
                        cr.new_path();
                        cr.arc(mid(i), at(*v), size * 0.28, 0.0, std::f64::consts::TAU);
                        let _ = cr.fill();
                    }
                }
            }
        }
    }
    cr.segment(left, at(0.0), right, at(0.0), 0.75, ch.ink);
    let every = ((size * 3.0 / slot).ceil() as usize).max(1);
    for (i, c) in cats.iter().enumerate().step_by(every) {
        let l = fonts::one_line(c, &d, (slot * every as f64 * 0.95).max(size));
        cr.color(ch.ink);
        cr.text(mid(i) - fonts::size(&l).0 / 2.0, bottom + size * 0.35, &l);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stacked_values_stand_on_each_other() {
        let s = |v: &[f64]| (String::new(), v.to_vec());
        let l = [s(&[1.0, -2.0]), s(&[3.0, 4.0]), s(&[f64::NAN, -2.0])];
        assert_eq!(spans(&l, Stack::Sum, 2), [[(0.0, 1.0), (0.0, -2.0)], [(1.0, 4.0), (0.0, 4.0)], [(4.0, 4.0), (-2.0, -4.0)]]);
        assert_eq!(spans(&l, Stack::Percent, 2)[1], [(25.0, 100.0), (0.0, 50.0)]);
    }
}
