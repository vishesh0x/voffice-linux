//! Empty places on a slide: what they ask for, and the button in a place for a picture, a table or a chart.

use crate::brand;
use crate::i18n::t;
use documents_core::slides::model::{Deck, SLine, SShape, SlideM};
use gtk::cairo::Context;
use std::f64::consts::PI;
use voffice_draw::ink::Ink;
use voffice_draw::slide_text;

/// What a place wants that is not text.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Thing {
    Picture,
    Table,
    Chart,
}

/// Whether a shape is an empty place that waits for words or a thing. It is on the screen only.
pub fn waits(s: &SShape) -> bool {
    if s.place.is_some() {
        return true;
    }
    let bare = s.fill.is_none() && s.line.is_none() && s.look.as_ref().is_none_or(|l| l.fill.is_none() && l.line.is_none());
    let thing = s.image.is_some() || s.table.is_some() || s.chart.is_some();
    s.key.is_some() && !thing && bare && !s.lines.is_empty() && s.lines.iter().all(|l| l.words().trim().is_empty())
}

pub fn thing(s: &SShape) -> Option<Thing> {
    match s.place.as_deref()? {
        "pic" | "clipArt" => Some(Thing::Picture),
        "tbl" => Some(Thing::Table),
        "chart" => Some(Thing::Chart),
        _ => None,
    }
}

/// The side of the button in the middle of a place of `w` x `h` pixels.
fn side(w: f64, h: f64) -> f64 {
    (w.min(h) * 0.4).clamp(16.0, 52.0)
}

/// Whether a point, measured from the corner of the place, is on its button.
pub fn on_button(w: f64, h: f64, x: f64, y: f64) -> bool {
    let s = side(w, h) / 2.0 + 4.0;
    (x - w / 2.0).abs() <= s && (y - h / 2.0).abs() <= s
}

fn round(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, PI * 1.5);
    cr.close_path();
}

/// The sign on the button, `s` pixels wide around (x, y).
fn sign(cr: &Context, thing: Thing, x: f64, y: f64, s: f64) {
    let (l, r, a, b) = (x - s / 2.0, x + s / 2.0, y - s * 0.4, y + s * 0.4);
    cr.set_line_width((s / 12.0).max(1.0));
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    match thing {
        Thing::Picture => {
            round(cr, l, a, s, b - a, s * 0.1);
            let _ = cr.stroke();
            cr.arc(l + s * 0.28, a + s * 0.24, s * 0.08, 0.0, PI * 2.0);
            let _ = cr.fill();
            cr.move_to(l + s * 0.1, b - s * 0.08);
            cr.line_to(l + s * 0.38, y + s * 0.02);
            cr.line_to(l + s * 0.56, y + s * 0.2);
            cr.line_to(l + s * 0.7, y + s * 0.06);
            cr.line_to(r - s * 0.08, b - s * 0.08);
            cr.close_path();
            let _ = cr.fill();
        }
        Thing::Table => {
            round(cr, l, a, s, b - a, s * 0.1);
            for (x0, y0, x1, y1) in [(l, a + (b - a) / 3.0, r, a + (b - a) / 3.0), (l, b - (b - a) / 3.0, r, b - (b - a) / 3.0), (x, a, x, b)] {
                cr.move_to(x0, y0);
                cr.line_to(x1, y1);
            }
            let _ = cr.stroke();
        }
        Thing::Chart => {
            for (i, h) in [0.45, 0.75, 1.0].into_iter().enumerate() {
                let w = s * 0.24;
                cr.rectangle(l + i as f64 * (s - w) / 2.0, b - (b - a) * h, w, (b - a) * h);
            }
            let _ = cr.fill();
        }
    }
}

/// Draws what a place of `w` x `h` pixels at (0, 0) asks for, in the look that its text gets. `k` is pixels a point.
pub fn hint(cr: &Context, sh: &SShape, w: f64, h: f64, k: f64) {
    let thing = thing(sh);
    let own = sh.prompt.as_deref().filter(|p| !p.trim().is_empty());
    let words = own.map_or_else(
        || {
            let text = match (thing, sh.place.as_deref()) {
                (Some(Thing::Picture), _) => t("Click to add a picture"),
                (Some(Thing::Table), _) => t("Click to add a table"),
                (Some(Thing::Chart), _) => t("Click to add a chart"),
                (_, Some("title" | "ctrTitle")) => t("Click to add title"),
                _ => t("Click to add text"),
            };
            text.to_string()
        },
        str::to_string,
    );
    let mut line = sh.lines.first().cloned().unwrap_or_else(|| SLine { size_pt: 18.0, spacing: 1.0, ..Default::default() });
    let ink = line.color.map_or(0x60_5A52, |c| c as u32);
    line.color = Some((0x9000_0000 | (ink & 0x00FF_FFFF)) as i32);
    line.ref_id = None;
    if let Some(p) = line.para.as_mut().filter(|p| line.prefix.is_empty() && p.indent < 0.0) {
        // With no number in front, all lines start where the number is.
        p.margin += p.indent;
        p.indent = 0.0;
    }
    line.runs.clear();
    if thing.is_some() {
        (line.align, line.bullet, line.list) = (1, false, 0);
        line.prefix.clear();
        line.bullet_char.clear();
    }
    let mut n = SShape { rotation: 0.0, flip_h: false, flip_v: false, ..sh.clone() };
    n.lines = words.split('\n').map(|t| SLine { text: format!("{}{t}", line.prefix), ..line.clone() }).collect();
    let (mut top, mut high) = (0.0, h);
    if let Some(thing) = thing {
        let s = side(w, h);
        cr.color(brand::now(brand::RED));
        round(cr, w / 2.0 - s / 2.0, h / 2.0 - s / 2.0, s, s, s * 0.24);
        let _ = cr.fill();
        cr.color(0xFFFF_FFFF);
        sign(cr, thing, w / 2.0, h / 2.0, s * 0.5);
        // The words are under the button.
        top = h / 2.0 + s * 0.6;
        high = h - top;
        if high < 12.0 {
            return;
        }
        (n.anchor, n.text_box) = (0, None);
        n.lines.iter_mut().for_each(|l| l.size_pt = l.size_pt.min((16.0 / k.min(1.0)) as f32));
    }
    // Words that do not fit get smaller: they are only a help, and never run over the next box.
    for _ in 0..8 {
        let l = slide_text::text_lines(&n, w / k, high / k);
        if l.first().is_none_or(|l| l.y * k >= -1.0) && l.last().is_none_or(|l| (l.y + l.h) * k <= high + 1.0) {
            break;
        }
        n.lines.iter_mut().for_each(|l| l.size_pt *= 0.82);
    }
    cr.translate(0.0, top);
    slide_text::text(cr, &n, w, high, k, false);
}

/// A small picture of a slide with what its empty places ask for.
pub fn small(cr: &Context, deck: &Deck, s: &SlideM, w: f64, h: f64) {
    voffice_draw::slide::slide(cr, deck, s, w, h);
    let k = w / f64::from(deck.w_pt.max(1.0));
    for sh in s.shapes.iter().filter(|s| waits(s)) {
        cr.saved(|cr| {
            let (sw, sh_) = (f64::from(sh.w) * w, f64::from(sh.h) * h);
            cr.translate(f64::from(sh.x) * w, f64::from(sh.y) * h);
            hint(cr, sh, sw, sh_, k);
        });
    }
    cr.frame_rect(0.5, 0.5, w - 1.0, h - 1.0, 1.0, 0xFFB9_B2A6);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_place_waits_and_a_full_one_does_not() {
        let empty = SShape { key: Some(2), lines: vec![SLine::default()], ..Default::default() };
        assert!(waits(&empty));
        assert!(!waits(&SShape { fill: Some(-1), ..empty.clone() }), "a drawn shape with no words is no place");
        assert!(waits(&SShape { fill: Some(-1), place: Some("body".into()), ..empty.clone() }));
        let full = SShape { lines: vec![SLine { text: "Words".into(), ..Default::default() }], ..empty.clone() };
        assert!(!waits(&full));
        let pic = SShape { place: Some("pic".into()), lines: vec![], ..empty };
        assert!(waits(&pic));
        assert_eq!(thing(&pic), Some(Thing::Picture));
        assert!(on_button(200.0, 100.0, 100.0, 50.0) && !on_button(200.0, 100.0, 20.0, 50.0));
    }
}
