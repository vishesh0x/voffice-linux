//! Pictures, shapes and charts in a document: how big they are, where they stand on the page, and how the text goes around them.

use super::block::{self, Block, Env};
use crate::ink::Ink;
use crate::{fonts, pics, slide};
use cairo::Context;
use documents_core::doc::geo::{Art, Drawing, Float, Inline, Spot, Wrap};
use documents_core::doc::object::Object;
use documents_core::doc::{Equation, Image, PageSetup, Para};
use documents_core::docs::math::{self, MathItem};
use documents_core::slides::model::{Deck, SlideM};
use std::rc::Rc;
use std::sync::Arc;

/// The font of equations: the one that stands for Cambria, whose letters are the usual ones of equations.
fn math_font(size: f32, italic: bool, bold: bool) -> pango::FontDescription {
    fonts::desc(Some("Cambria Math"), f64::from(size), bold, italic)
}

/// An equation from its source, laid out with the letters that [`equation`] draws.
pub fn equation_layout(src: &str, size: f32) -> math::MathLayout {
    math::layout_with(&math::parse(src), size, &|t, size, italic, bold| fonts::size(&fonts::layout(t, &math_font(size, italic, bold))).0 as f32)
}

/// Draws an equation with its top left corner at (0, 0).
pub fn equation(cr: &Context, l: &math::MathLayout, ink: u32) {
    cr.saved(|cr| {
        cr.translate(0.0, f64::from(l.ascent));
        for i in &l.items {
            match i {
                MathItem::Glyph { x, y, text, size, italic, bold, error } => {
                    let t = fonts::layout(text, &math_font(*size, *italic, *bold));
                    let base = fonts::pt(t.baseline());
                    cr.color(if *error { 0xFFC4_1A1A } else { ink });
                    cr.text(f64::from(*x), f64::from(*y) - base, &t);
                }
                MathItem::Line { x1, y1, x2, y2, width } => cr.segment(f64::from(*x1), f64::from(*y1), f64::from(*x2), f64::from(*y2), f64::from(*width), ink),
                MathItem::Radical { points, width } | MathItem::Polyline { points, width } => {
                    cr.new_path();
                    points.iter().for_each(|p| cr.line_to(f64::from(p.x), f64::from(p.y)));
                    cr.set_line_width(f64::from(*width));
                    cr.set_line_join(cairo::LineJoin::Round);
                    cr.color(ink);
                    let _ = cr.stroke();
                }
            }
        }
    });
}

/// An object laid out in its size.
pub struct ArtLay {
    pub w: f64,
    pub h: f64,
    /// How much of the height is under the line of the text.
    pub low: f64,
    kind: Kind,
}

enum Kind {
    Picture { surface: Option<Rc<cairo::ImageSurface>>, crop: pics::Crop, turn: f64 },
    Shapes { deck: Deck, texts: Vec<Option<Text>> },
    /// A thing of the file that the core gives no shapes for.
    Object(Arc<Object>),
    Math(math::MathLayout, u32),
}

/// The text of one shape.
struct Text {
    blocks: Vec<Block>,
    /// The width that the text was laid out for, and its height.
    w: f64,
    h: f64,
    /// The box of the shape and the room in it.
    size: (f64, f64),
    pads: [f64; 4],
    anchor: i32,
    turn: f64,
}

impl ArtLay {
    pub fn new(art: &Art, w: f32, h: f32, env: Env, depth: usize) -> ArtLay {
        let (w, h) = (f64::from(w), f64::from(h));
        let mut h = h;
        let kind = match art {
            Art::Picture(im) => Kind::Picture { surface: pics::get(&im.bytes), crop: crop_of(im), turn: f64::from(im.rotation.rem_euclid(360)) },
            Art::Shapes(d) => shapes(d, w, &mut h, env, depth),
        };
        ArtLay { w, h, low: 0.0, kind }
    }

    pub fn of_line(i: &Inline, env: Env, depth: usize) -> ArtLay {
        ArtLay::new(&i.art, i.w, i.h, env, depth)
    }

    /// An object without shapes, not smaller than a letter and not wider than the column.
    pub fn of_object(o: &Arc<Object>, least: f64, width: f64) -> ArtLay {
        let (w, h) = (f64::from(o.w).max(least), f64::from(o.h).max(least));
        let k = (width / w).min(1.0);
        ArtLay { w: w * k, h: h * k, low: 0.0, kind: Kind::Object(o.clone()) }
    }

    /// An equation, with letters of `size` points in the colour `ink`.
    pub fn of_math(m: &Equation, size: f64, ink: u32) -> Option<ArtLay> {
        let src = math::from_omml(&m.xml);
        if src.trim().is_empty() {
            return None;
        }
        let l = equation_layout(&src, size as f32);
        let (up, low) = (f64::from(l.ascent), f64::from(l.descent));
        (l.width > 0.0).then(|| ArtLay { w: f64::from(l.width) + 1.0, h: up + low, low, kind: Kind::Math(l, ink) })
    }

    /// Draws the object with its top left corner at (x, y).
    pub fn draw(&self, cr: &Context, x: f64, y: f64) {
        cr.saved(|cr| {
            cr.translate(x, y);
            match &self.kind {
                Kind::Picture { surface: Some(s), crop, turn } => {
                    if *turn == 0.0 {
                        return pics::draw(cr, s, 0.0, 0.0, self.w, self.h, *crop, 1.0);
                    }
                    cr.translate(self.w / 2.0, self.h / 2.0);
                    cr.rotate(turn.to_radians());
                    let (w, h) = if turn % 180.0 == 90.0 { (self.h, self.w) } else { (self.w, self.h) };
                    pics::draw(cr, s, -w / 2.0, -h / 2.0, w, h, *crop, 1.0);
                }
                Kind::Picture { .. } => missing(cr, self.w, self.h),
                Kind::Object(o) => object(cr, o, self.w, self.h),
                Kind::Math(l, ink) => equation(cr, l, *ink),
                Kind::Shapes { deck, texts } => {
                    let Some(s) = deck.slides.first() else { return };
                    for (sh, text) in s.shapes.iter().zip(texts) {
                        slide::shape(cr, deck, s, sh, self.w, self.h);
                        let Some(t) = text else { continue };
                        cr.saved(|cr| {
                            cr.translate(f64::from(sh.x) * self.w + t.size.0 / 2.0, f64::from(sh.y) * self.h + t.size.1 / 2.0);
                            cr.rotate((f64::from(sh.rotation) + t.turn).to_radians());
                            let (w, h) = if t.turn % 180.0 != 0.0 { (t.size.1, t.size.0) } else { t.size };
                            let room = h - t.pads[1] - t.pads[3] - t.h;
                            let down = match t.anchor { 1 => room / 2.0, 2 => room, _ => 0.0 };
                            super::paint::blocks(cr, &t.blocks, -w / 2.0 + t.pads[0], -h / 2.0 + t.pads[1] + down.max(0.0), t.w, None);
                        });
                    }
                }
            }
        });
    }
}

/// A chart or another object of the file: the chart itself, else the picture that the file has of it, else a box with its name.
fn object(cr: &Context, o: &Object, w: f64, h: f64) {
    if let Some(c) = o.chart() {
        return slide::chart_in(cr, &c, w, h, 1.0, 0xFF40_4040, 10.0);
    }
    if let Some((im, s)) = o.picture.as_ref().and_then(|im| Some((im, pics::get(&im.bytes)?))) {
        return pics::draw(cr, &s, 0.0, 0.0, w, h, crop_of(im), 1.0);
    }
    cr.fill_rect(0.0, 0.0, w, h, 0xFFF4_F2EE);
    cr.frame_rect(0.5, 0.5, (w - 1.0).max(0.5), (h - 1.0).max(0.5), 0.75, 0xFFB5_AFA3);
    if h < 14.0 || w < 30.0 {
        return;
    }
    let l = fonts::layout(&o.name, &fonts::desc(Some("Arial"), 9.0, false, false));
    l.set_width(fonts::units(w - 8.0));
    l.set_height(fonts::units(h - 4.0));
    l.set_ellipsize(pango::EllipsizeMode::End);
    l.set_alignment(pango::Alignment::Center);
    cr.color(0xFF60_5C54);
    cr.text(4.0, ((h - fonts::size(&l).1) / 2.0).max(2.0), &l);
}

/// A picture that cannot be read shows its place.
pub fn missing(cr: &Context, w: f64, h: f64) {
    cr.fill_rect(0.0, 0.0, w, h, 0xFFF0_EEE9);
    cr.frame_rect(0.5, 0.5, w - 1.0, h - 1.0, 1.0, 0xFFB5_AFA3);
    cr.segment(0.0, 0.0, w, h, 0.75, 0xFFB5_AFA3);
    cr.segment(w, 0.0, 0.0, h, 0.75, 0xFFB5_AFA3);
}

pub fn crop_of(im: &Image) -> pics::Crop {
    let c = |v: f32| f64::from(v.clamp(0.0, 0.95));
    pics::Crop { l: c(im.crop_l), t: c(im.crop_t), r: c(im.crop_r), b: c(im.crop_b) }
}

fn shapes(d: &Drawing, w: f64, h: &mut f64, env: Env, depth: usize) -> Kind {
    // A box that grows with its text makes the whole drawing higher when it is as high as that.
    let mut most = *h;
    let texts: Vec<Option<Text>> = d
        .parts
        .iter()
        .map(|p| {
            if p.text.is_empty() || depth > 12 {
                return None;
            }
            let size = (f64::from(p.shape.w) * w, f64::from(p.shape.h) * *h);
            let pads = p.insets.map(f64::from);
            let across = if p.turn % 180 != 0 { size.1 } else { size.0 };
            let inner = (across - pads[0] - pads[2]).max(8.0);
            let blocks = block::story(&p.text, None, inner, 2000.0, env, depth + 1, None);
            // The space under the last paragraph is no part of the text.
            let tall = blocks.last().map_or(0.0, |b| b.y + b.h);
            if p.grow && p.turn % 180 == 0 && p.shape.h > 0.98 {
                most = most.max(tall + pads[1] + pads[3]);
            }
            Some(Text { blocks, w: inner, h: tall, size, pads, anchor: p.anchor, turn: f64::from(p.turn) })
        })
        .collect();
    let texts = texts
        .into_iter()
        .zip(&d.parts)
        .map(|(t, p)| t.map(|t| if most > *h { Text { size: (t.size.0, f64::from(p.shape.h) * most), ..t } } else { t }))
        .collect();
    *h = most;
    let slide = SlideM { shapes: d.parts.iter().map(|p| p.shape.clone()).collect(), ..SlideM::default() };
    Kind::Shapes { deck: Deck { slides: vec![slide], w_pt: w as f32, h_pt: *h as f32 }, texts }
}

/// An object that stands on the page.
pub struct FloatLay {
    pub art: ArtLay,
    pub x: Spot,
    pub y: Spot,
    pub behind: bool,
    pub wrap: Wrap,
    /// The room to the text: left, top, right, bottom.
    pub room: [f64; 4],
}

impl FloatLay {
    pub fn new(f: &Float, env: Env, depth: usize) -> FloatLay {
        FloatLay { art: ArtLay::new(&f.art, f.w, f.h, env, depth), x: f.x, y: f.y, behind: f.behind, wrap: f.wrap, room: f.room.map(f64::from) }
    }

    /// Its corner.
    pub fn place(&self, a: &Area) -> (f64, f64) {
        spot_in(&self.x, &self.y, (self.art.w, self.art.h), a)
    }

    /// The part of the page that the text keeps clear.
    pub fn zone(&self, (x, y): (f64, f64)) -> Option<Zone> {
        if self.wrap == Wrap::None {
            return None;
        }
        let r = &self.room;
        Some(Zone { x0: x - r[0], x1: x + self.art.w + r[2], y0: y - r[1], y1: y + self.art.h + r[3], whole: self.wrap == Wrap::TopBottom })
    }
}

/// The corner of an object of this size.
pub fn spot_in(x: &Spot, y: &Spot, (w, h): (f64, f64), a: &Area) -> (f64, f64) {
    let at = |s: &Spot, size: f64, r: (f64, f64)| match s.align {
        1 => r.0,
        // A cell has no end: what counts from it stands at the start.
        2 | 3 if r.1 == f64::MAX => r.0,
        2 => (r.0 + r.1 - size) / 2.0,
        3 => r.1 - size,
        _ => r.0 + f64::from(s.by),
    };
    let left = at(x, w, a.h[usize::from(x.from.min(3))]);
    let top = at(y, h, a.v[usize::from(y.from.min(3))]);
    // It does not go out of the page at the bottom.
    let top = if y.from == 2 && h < a.v[0].1 - a.v[0].0 { top.min(a.v[0].1 - h).max(a.v[0].0) } else { top };
    (left, top)
}

/// What the places of objects count from: the page, its margins, the column or paragraph, and the margin at the far side.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub h: [(f64, f64); 4],
    pub v: [(f64, f64); 4],
}

impl Area {
    /// The page, for a paragraph at `y` in a column.
    pub fn page(s: &PageSetup, column: (f64, f64), y: f64) -> Area {
        let (w, h) = (f64::from(s.w), f64::from(s.h));
        let (l, r, t, b) = (f64::from(s.left), w - f64::from(s.right), f64::from(s.top), h - f64::from(s.bottom));
        Area { h: [(0.0, w), (l, r), column, (r, w)], v: [(0.0, h), (t, b), (y, b), (b, h)] }
    }

    /// A cell or a shape: everything counts from its corner.
    pub fn cell(x: f64, width: f64, top: f64, y: f64) -> Area {
        let (h, v) = ((x, x + width), (top, f64::MAX));
        Area { h: [h; 4], v: [v, v, (y, f64::MAX), v] }
    }
}

/// A part of the page that text goes around.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Zone {
    pub x0: f64,
    pub x1: f64,
    pub y0: f64,
    pub y1: f64,
    /// No text beside it.
    pub whole: bool,
}

impl Zone {
    /// The same zone for something whose corner is at (x, y).
    pub fn from(self, x: f64, y: f64) -> Zone {
        Zone { x0: self.x0 - x, x1: self.x1 - x, y0: self.y0 - y, y1: self.y1 - y, ..self }
    }
}

/// The least room beside an object for text, as Word has it.
const BESIDE: f64 = 72.0;

/// The room for something with height `h` at `y` between `l` and `r`. Err: there is none, and the text goes on at that height.
pub fn free(zones: &[Zone], y: f64, h: f64, (mut l, mut r): (f64, f64)) -> Result<(f64, f64), f64> {
    let least = BESIDE.min((r - l) * 0.5);
    let near = |z: &&Zone, l: f64, r: f64| z.y0 < y + h - 0.01 && z.y1 > y + 0.01 && z.x0 < r - 0.5 && z.x1 > l + 0.5;
    let mut under = f64::MAX;
    for z in zones {
        if !near(&z, l, r) {
            continue;
        }
        under = under.min(z.y1);
        if z.whole {
            return Err(z.y1);
        }
        if z.x0 - l >= r - z.x1 { r = z.x0 } else { l = z.x1 }
        if r - l < least {
            return Err(under);
        }
    }
    Ok((l, r))
}

/// Whether the paragraph at `y` does not see its own object: a paragraph that begins with a picture (a logo) stands beside an
/// object that starts lower, also where text would go under it.
pub fn passes(p: &Para, z: &Zone, y: f64) -> bool {
    z.whole && z.y0 > y + 3.0 && p.runs.first().is_some_and(|r| r.art.is_some())
}

/// The first height from `y` where something `h` high has all the room from `l` to `r`.
pub fn clear(zones: &[Zone], mut y: f64, h: f64, (l, r): (f64, f64)) -> f64 {
    for _ in 0..=zones.len() {
        match zones.iter().filter(|z| z.y0 < y + h - 0.01 && z.y1 > y + 0.01 && z.x0 < r - 0.5 && z.x1 > l + 0.5).map(|z| z.y1).reduce(f64::min) {
            Some(next) => y = next,
            None => break,
        }
    }
    y
}
