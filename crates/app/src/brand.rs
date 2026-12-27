//! The Voffice look: paper, ink, one red pencil, and a sticker for each kind of file.

use gtk::prelude::*;
use gtk::{gdk, glib};
use voffice_files::Family;

/// (light, dark)
type Pair = (u32, u32);
pub const PAPER: Pair = (0xF7F5F0, 0x141311);
pub const INK: Pair = (0x1A1917, 0xEDEAE3);
pub const INK2: Pair = (0x5C5850, 0xB3AEA4);
pub const RULE: Pair = (0xC9C3B6, 0x45423D);
pub const RULE_STRONG: Pair = (0x8C877D, 0x85807A);
pub const DESK: Pair = (0xE7E3DA, 0x0F0E0D);
pub const CARD: Pair = (0xFFFFFF, 0x1B1A18);
pub const RED: Pair = (0xC4421A, 0xC94E22);
pub const RED_TEXT: Pair = (0xC4421A, 0xFF8F66);
pub const RED_WASH: Pair = (0xF9DCD0, 0x5C1E08);

pub fn dark() -> bool {
    adw::StyleManager::default().is_dark()
}

pub fn high_contrast() -> bool {
    adw::StyleManager::default().is_high_contrast()
}

pub fn now(p: Pair) -> u32 {
    let c = if dark() { p.1 } else { p.0 };
    0xFF00_0000
        | match (high_contrast(), p) {
            (true, RULE) => now_plain(RULE_STRONG),
            (true, INK2) => now_plain((0x3B3934, 0xD6D1C7)),
            (true, DESK) => now_plain((0xD8D3C8, 0x0F0E0D)),
            _ => c,
        }
}

fn now_plain(p: Pair) -> u32 {
    if dark() { p.1 } else { p.0 }
}

pub fn rgba(c: u32) -> gdk::RGBA {
    let f = |s: u32| ((c >> s) & 0xFF) as f32 / 255.0;
    gdk::RGBA::new(f(16), f(8), f(0), f(24))
}

pub fn color(p: Pair) -> gdk::RGBA {
    rgba(now(p))
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Doc,
    Sheet,
    Slides,
    Pdf,
    Text,
    Pic,
}

impl Kind {
    pub fn of(name: &str) -> Kind {
        let ext = documents_core::office_logic::format_ext(name);
        match (ext.as_str(), Family::of_name(name)) {
            ("txt" | "md" | "markdown" | "text" | "log", _) => Kind::Text,
            (_, Some(Family::Sheet)) => Kind::Sheet,
            (_, Some(Family::Slides)) => Kind::Slides,
            (_, Some(Family::Pdf)) => Kind::Pdf,
            (_, Some(Family::Picture)) => Kind::Pic,
            _ => Kind::Doc,
        }
    }

    pub fn of_family(f: Family) -> Kind {
        match f {
            Family::Word => Kind::Doc,
            Family::Sheet => Kind::Sheet,
            Family::Slides => Kind::Slides,
            Family::Pdf => Kind::Pdf,
            Family::Picture => Kind::Pic,
        }
    }

    pub fn ink(self) -> Pair {
        match self {
            Kind::Doc => (0x2B5BA6, 0x9DB8E8),
            Kind::Sheet => (0x2B7148, 0x8FCBA4),
            Kind::Slides => (0xB9531E, 0xF0A57E),
            Kind::Pdf => (0xAF2A22, 0xEFA39C),
            Kind::Text => (0x5C5850, 0xB3AEA4),
            Kind::Pic => (0x6E4C9A, 0xC6B0E6),
        }
    }

    fn tag(self) -> (&'static str, &'static str, &'static str) {
        match self {
            Kind::Doc => ("DOC", "doc", "Word document"),
            Kind::Sheet => ("SHEET", "sheet", "spreadsheet"),
            Kind::Slides => ("SLIDES", "slides", "presentation"),
            Kind::Pdf => ("PDF", "pdf", "PDF document"),
            Kind::Text => ("TEXT", "text", "text file"),
            Kind::Pic => ("PIC", "pic", "picture"),
        }
    }

    pub fn words(self) -> std::borrow::Cow<'static, str> {
        crate::i18n::t(self.tag().2)
    }

    /// The label that is stuck on a file of this kind. The words for a screen reader are in the row that holds it.
    pub fn sticker(self) -> gtk::Label {
        let l = gtk::Label::builder().label(&*crate::i18n::t(self.tag().0)).accessible_role(gtk::AccessibleRole::Presentation).build();
        l.add_css_class("sticker");
        l.add_css_class(self.tag().1);
        l
    }
}

/// A line drawn with the red pencil under a title. The title's text decides its shape, so it stays the same.
pub fn red_line(seed: &str, width: i32) -> gtk::DrawingArea {
    let n = seed.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    let f = move |k: u32| f64::from((n >> (k * 5)) % 32) / 31.0;
    let a = gtk::DrawingArea::builder().content_width(width).content_height(8).halign(gtk::Align::Start).accessible_role(gtk::AccessibleRole::Presentation).build();
    let shown = std::rc::Rc::new(std::cell::Cell::new(1.0));
    let s = shown.clone();
    a.set_draw_func(move |_, cr, w, _| {
        let w = f64::from(w) - 3.0;
        let c = color(RED);
        cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), 1.0);
        cr.set_line_width(2.0);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.rectangle(0.0, 0.0, 3.0 + w * s.get(), 8.0);
        cr.clip();
        cr.move_to(1.5, 4.0 + f(0) - 0.5);
        cr.curve_to(w * 0.3, 2.0 + f(1) * 1.5, w * 0.62, 5.0 + f(2) * 1.5, w, 3.0 + f(3) * 1.5);
        let _ = cr.stroke();
    });
    a.connect_map(move |a| {
        if !a.settings().is_gtk_enable_animations() {
            return;
        }
        shown.set(0.0);
        let (from, s) = (std::cell::Cell::new(None), shown.clone());
        a.add_tick_callback(move |a, clock| {
            let t0 = from.get().unwrap_or_else(|| {
                from.set(Some(clock.frame_time()));
                clock.frame_time()
            });
            let t = ((clock.frame_time() - t0) as f64 / 280_000.0).min(1.0);
            s.set(1.0 - (1.0 - t).powi(3));
            a.queue_draw();
            if t < 1.0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    });
    a
}

/// A rubber stamp that lands on the bar when something is done. It is drawn here and not turned with CSS, because GTK
/// stops the program with an error when it animates a turned widget.
pub fn stamp(text: &str) -> gtk::DrawingArea {
    use voffice_draw::{fonts, ink::Ink};
    let l = fonts::layout(text, &fonts::desc(Some("Paper Mono"), 8.5, true, false));
    let (w, h) = fonts::size(&l);
    let (w, h) = (w * 1.333 + 16.0, h * 1.333 + 5.0);
    let a = gtk::DrawingArea::builder().content_width(w as i32 + 10).content_height(26).accessible_role(gtk::AccessibleRole::Presentation).build();
    let grown = std::rc::Rc::new(std::cell::Cell::new(1.0));
    let g = grown.clone();
    a.set_draw_func(move |_, cr, aw, ah| {
        let k = g.get();
        cr.translate(f64::from(aw) / 2.0, f64::from(ah) / 2.0);
        cr.rotate(-4f64.to_radians());
        cr.scale(k, k);
        cr.color(0xFF00_0000 | now(RED));
        cr.round_rect(-w / 2.0, -h / 2.0, w, h, 3.0);
        cr.set_line_width(1.5);
        let _ = cr.stroke();
        cr.scale(1.333, 1.333);
        cr.text((-w / 2.0 + 8.0) / 1.333, (-h / 2.0 + 2.5) / 1.333, &l);
    });
    a.connect_map(move |a| {
        if !a.settings().is_gtk_enable_animations() {
            return;
        }
        let (from, g) = (std::cell::Cell::new(None), grown.clone());
        g.set(1.35);
        a.add_tick_callback(move |a, clock| {
            let t0 = from.get().unwrap_or_else(|| {
                from.set(Some(clock.frame_time()));
                clock.frame_time()
            });
            let t = ((clock.frame_time() - t0) as f64 / 160_000.0).min(1.0);
            // It lands a little too hard and comes back.
            g.set(1.0 + 0.35 * (1.0 - t).powi(2) * (1.0 - 1.6 * t));
            a.queue_draw();
            if t < 1.0 { glib::ControlFlow::Continue } else { glib::ControlFlow::Break }
        });
    });
    a
}

/// The mark: a strip of paper folded into a V.
pub fn mark(size: i32) -> gtk::Image {
    let svg = include_str!("../data/brand/mark.svg");
    let svg = if dark() { svg.replace("#1A1917", "#F7F5F0") } else { svg.to_string() };
    let p = gtk::Image::builder().pixel_size(size).halign(gtk::Align::Center).valign(gtk::Align::Center).accessible_role(gtk::AccessibleRole::Presentation).build();
    if let Ok(t) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(svg.replace("viewBox", "width=\"480\" height=\"432\" viewBox").into_bytes())) {
        p.set_paintable(Some(&t));
    }
    p
}

fn css(dark: bool) -> String {
    let c = |p: Pair| format!("#{:06X}", now(p) & 0xFF_FFFF);
    let mut s = String::new();
    for (name, p) in [
        ("paper", PAPER),
        ("ink", INK),
        ("ink2", INK2),
        ("rule", RULE),
        ("rule_strong", RULE_STRONG),
        ("desk", DESK),
        ("card", CARD),
        ("red", RED),
        ("red_text", RED_TEXT),
        ("red_wash", RED_WASH),
    ] {
        s += &format!("@define-color v_{name} {};\n", c(p));
    }
    s += "@define-color accent_bg_color @v_red;\n@define-color accent_fg_color #FFFFFF;\n@define-color accent_color @v_red_text;\n";
    for (k, turn) in [(Kind::Doc, -2.0), (Kind::Sheet, 1.5), (Kind::Slides, -1.0), (Kind::Pdf, 2.0), (Kind::Text, -1.5), (Kind::Pic, 1.0)] {
        let (_, class, _) = k.tag();
        let ink = c(k.ink());
        s += &format!(".sticker.{class} {{ background: {ink}; transform: rotate({turn}deg); }}\n.kind-ink.{class} {{ color: {ink}; }}\n");
    }
    s += if dark { ".sticker { color: #141311; }\n" } else { ".sticker { color: #FFFFFF; }\n" };
    s + include_str!("../data/style.css")
}

/// The free fonts that come with the program and have the widths of Calibri, Cambria, Arial, Times New Roman and Courier
/// New. They are in `share/voffice/fonts` next to the `bin` folder of the program, or in `data/fonts` of the source.
/// Needs no display: a conversion to PDF uses them too.
pub fn document_fonts() {
    let Ok(exe) = std::env::current_exe() else { return };
    let places = exe.ancestors().skip(1).take(4).flat_map(|p| [p.join("share/voffice/fonts"), p.join("data/fonts")]);
    if let Some(p) = places.into_iter().find(|p| p.join("Carlito-Regular.ttf").is_file()) {
        voffice_draw::fonts::add(&p);
    }
}

/// Loads the fonts and the styles, and follows the light and dark setting.
pub fn start() {
    document_fonts();
    let fonts = glib::user_cache_dir().join("voffice/fonts");
    for (name, bytes) in [
        ("PaperMono.ttf", &include_bytes!("../data/fonts/PaperMono.ttf")[..]),
        ("AtkinsonHyperlegibleNext.ttf", &include_bytes!("../data/fonts/AtkinsonHyperlegibleNext.ttf")[..]),
    ] {
        let p = fonts.join(name);
        if std::fs::metadata(&p).map_or(true, |m| m.len() != bytes.len() as u64) {
            let _ = std::fs::create_dir_all(&fonts).and_then(|_| std::fs::write(&p, bytes));
        }
        voffice_draw::fonts::add(&p);
    }
    let Some(display) = gdk::Display::default() else { return };
    let provider = gtk::CssProvider::new();
    let m = adw::StyleManager::default();
    provider.load_from_string(&css(m.is_dark()));
    gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
    let p = provider.clone();
    m.connect_dark_notify(move |m| p.load_from_string(&css(m.is_dark())));
    m.connect_high_contrast_notify(move |m| provider.load_from_string(&css(m.is_dark())));
    gtk::IconTheme::for_display(&display).add_resource_path("/in/visheshraghuvanshi/Voffice/icons");
}
