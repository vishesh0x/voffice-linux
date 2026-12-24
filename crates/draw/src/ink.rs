//! Small helpers over a Cairo context. A Cairo error (a full disk while a PDF is written, for example) stays on the
//! context, and the exporters check it at the end; so the drawing code does not look at each result.

use cairo::Context;

pub fn rgba(c: u32) -> (f64, f64, f64, f64) {
    let f = |s: u32| f64::from((c >> s) & 0xFF) / 255.0;
    (f(16), f(8), f(0), f(24))
}

/// How light a colour looks, 0 to 1.
pub fn luminance(c: u32) -> f64 {
    let (r, g, b, _) = rgba(c);
    0.299 * r + 0.587 * g + 0.114 * b
}

pub fn mix(a: u32, b: u32, t: f64) -> u32 {
    let ch = |s: u32| {
        let (x, y) = (f64::from((a >> s) & 0xFF), f64::from((b >> s) & 0xFF));
        ((x + (y - x) * t.clamp(0.0, 1.0)).round() as u32) << s
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

pub trait Ink {
    fn color(&self, argb: u32);
    fn fill_rect(&self, x: f64, y: f64, w: f64, h: f64, argb: u32);
    fn frame_rect(&self, x: f64, y: f64, w: f64, h: f64, width: f64, argb: u32);
    fn segment(&self, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, argb: u32);
    fn round_rect(&self, x: f64, y: f64, w: f64, h: f64, r: f64);
    /// Runs `f` and puts the state of the context back.
    fn saved(&self, f: impl FnOnce(&Context));
    /// Shows a laid-out text with its top left corner at (x, y).
    fn text(&self, x: f64, y: f64, l: &pango::Layout);
}

impl Ink for Context {
    fn color(&self, argb: u32) {
        let (r, g, b, a) = rgba(argb);
        self.set_source_rgba(r, g, b, a);
    }

    fn fill_rect(&self, x: f64, y: f64, w: f64, h: f64, argb: u32) {
        if argb >> 24 != 0 && w > 0.0 && h > 0.0 {
            self.color(argb);
            self.rectangle(x, y, w, h);
            let _ = self.fill();
        }
    }

    fn frame_rect(&self, x: f64, y: f64, w: f64, h: f64, width: f64, argb: u32) {
        self.color(argb);
        self.set_line_width(width);
        self.rectangle(x, y, w, h);
        let _ = self.stroke();
    }

    fn segment(&self, x0: f64, y0: f64, x1: f64, y1: f64, width: f64, argb: u32) {
        self.color(argb);
        self.set_line_width(width);
        self.move_to(x0, y0);
        self.line_to(x1, y1);
        let _ = self.stroke();
    }

    fn round_rect(&self, x: f64, y: f64, w: f64, h: f64, r: f64) {
        let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
        let q = std::f64::consts::FRAC_PI_2;
        self.new_sub_path();
        self.arc(x + w - r, y + r, r, -q, 0.0);
        self.arc(x + w - r, y + h - r, r, 0.0, q);
        self.arc(x + r, y + h - r, r, q, 2.0 * q);
        self.arc(x + r, y + r, r, 2.0 * q, 3.0 * q);
        self.close_path();
    }

    fn saved(&self, f: impl FnOnce(&Context)) {
        let _ = self.save();
        f(self);
        let _ = self.restore();
    }

    fn text(&self, x: f64, y: f64, l: &pango::Layout) {
        self.move_to(x, y);
        pangocairo::functions::show_layout(self, l);
    }
}
