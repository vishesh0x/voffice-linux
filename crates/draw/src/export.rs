//! Pages for printing and PDF files, for every kind of document.

use crate::fonts;
use crate::ink::Ink;
use crate::sheet::{self, Look, Painter};
use documents_core::sheet_print::{self, banner, BannerFacts, BannerText, Paper, Piece, HEADS, PT};
use crate::slide;
use crate::word::{paint, DocLayout, Layouter, View};
use cairo::{Context, PdfSurface};
use documents_core::doc::Doc;
use documents_core::slides::model::Deck;
use documents_core::Book;

/// Something that can be drawn page by page. Sizes are points.
pub trait Pages {
    fn count(&self) -> usize;
    fn size(&self, page: usize) -> (f64, f64);
    fn draw(&mut self, cr: &Context, page: usize);
    /// Tells the name of the file and its folder, for pages that show them.
    fn named(&mut self, _file: &str, _folder: &str) {}
}

pub struct DocPages {
    doc: Doc,
    layout: DocLayout,
}

impl DocPages {
    /// Printed pages show the text with its tracked changes accepted.
    pub fn new(doc: &Doc) -> DocPages {
        let doc = doc.accepted().into_owned();
        let layout = Layouter::default().run(&doc, View::default(), None);
        DocPages { doc, layout }
    }
}

impl Pages for DocPages {
    fn count(&self) -> usize {
        self.layout.pages.len()
    }
    fn size(&self, page: usize) -> (f64, f64) {
        self.layout.size(page)
    }
    fn draw(&mut self, cr: &Context, page: usize) {
        paint::page(cr, &self.doc, &self.layout, page);
    }
}

pub struct DeckPages {
    deck: Deck,
    slides: Vec<usize>,
}

impl DeckPages {
    pub fn new(deck: Deck, hidden: bool) -> DeckPages {
        let slides = (0..deck.slides.len()).filter(|i| hidden || !deck.slides[*i].hidden).collect();
        DeckPages { deck, slides }
    }
}

impl Pages for DeckPages {
    fn count(&self) -> usize {
        self.slides.len()
    }
    fn size(&self, _: usize) -> (f64, f64) {
        (f64::from(self.deck.w_pt.max(1.0)), f64::from(self.deck.h_pt.max(1.0)))
    }
    fn draw(&mut self, cr: &Context, page: usize) {
        if let Some(s) = self.slides.get(page).and_then(|i| self.deck.slides.get(*i)) {
            let (w, h) = self.size(page);
            slide::slide(cr, &self.deck, s, w, h);
        }
    }
}

/// Sheets on paper, each with the page setup that its file has.
pub struct SheetPages {
    book: Book,
    paper: Paper,
    painter: Painter,
    facts: BannerFacts,
}

impl SheetPages {
    /// `sheets`: which sheets, in order.
    pub fn new(mut book: Book, sheets: &[usize]) -> SheetPages {
        let paper = sheet_print::paper(&book, sheets, &mut sheet::measure);
        // Printed sheets have no frozen part and no marks of notes, and the lines between the cells only when the setup says so.
        for s in &mut book.sheets {
            s.freeze_rows = 0;
            s.freeze_cols = 0;
            s.comments.clear();
        }
        for p in &paper.sheets {
            book.sheets[p.sheet].hide_gridlines = !p.setup.lines;
        }
        let now = |f: &str| pango::glib::DateTime::now_local().and_then(|d| d.format(f)).map_or_else(|_| String::new(), Into::into);
        let facts = BannerFacts { pages: paper.parts.len() as u32, date: now("%x"), time: now("%H:%M"), ..Default::default() };
        SheetPages { book, paper, painter: Painter::default(), facts }
    }

    fn heads(&self, cr: &Context, page: usize, pieces: &[Piece]) {
        let p = &self.paper.sheets[self.paper.parts[page].sheet];
        let k = p.scale * PT;
        let (Some(x0), Some(y0)) = (pieces.iter().map(|p| p.x).reduce(f64::min), pieces.iter().map(|p| p.y).reduce(f64::min)) else { return };
        let (hw, hh) = (HEADS.0 * k, HEADS.1 * k);
        let one = |x: f64, y: f64, w: f64, h: f64, t: &str| {
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            cr.frame_rect(x, y, w, h, 0.5, 0xFF00_0000);
            let l = fonts::layout(t, &fonts::desc(Some("Calibri"), 11.0 * p.scale, false, false));
            let (tw, th) = fonts::size(&l);
            cr.color(0xFF00_0000);
            cr.text(x + (w - tw) / 2.0, y + (h - th) / 2.0, &l);
        };
        one(x0 - hw, y0 - hh, hw, hh, "");
        for q in pieces.iter().filter(|q| q.y == y0) {
            for c in q.c1..=q.c2 {
                one(q.x + (p.grid.cols.pos(c) - p.grid.cols.pos(q.c1)) * k, y0 - hh, p.grid.cols.size(c) * k, hh, &documents_core::col_name(c));
            }
        }
        for q in pieces.iter().filter(|q| q.x == x0) {
            for r in q.r1..=q.r2 {
                one(x0 - hw, q.y + (p.grid.rows.pos(r) - p.grid.rows.pos(q.r1)) * k, hw, p.grid.rows.size(r) * k, &(r + 1).to_string());
            }
        }
    }

    fn banners(&self, cr: &Context, page: usize) {
        let q = self.paper.parts[page];
        let p = &self.paper.sheets[q.sheet];
        let (head, foot) = p.setup.banners(q.number, q.first);
        let facts = BannerFacts { page: q.number, sheet: self.book.sheets[p.sheet].name.clone(), ..self.facts.clone() };
        let k = if p.setup.banner_scales { p.scale } else { 1.0 };
        let (left, width) = (p.setup.margins[0], p.setup.size.0 - p.setup.margins[0] - p.setup.margins[1]);
        for (code, below) in [(head, false), (foot, true)] {
            for (i, texts) in banner(code, &facts).iter().enumerate().filter(|t| !t.1.is_empty()) {
                let l = banner_layout(texts, k);
                l.set_width(fonts::units(width.max(10.0)));
                l.set_wrap(pango::WrapMode::WordChar);
                l.set_alignment([pango::Alignment::Left, pango::Alignment::Center, pango::Alignment::Right][i]);
                let y = if below { p.setup.size.1 - p.setup.edges.1 - fonts::size(&l).1 } else { p.setup.edges.0 };
                cr.color(0xFF00_0000);
                cr.text(left, y, &l);
            }
        }
    }
}

fn banner_layout(texts: &[BannerText], k: f64) -> pango::Layout {
    let all: String = texts.iter().map(|t| t.text.as_str()).collect();
    let l = fonts::layout(&all, &fonts::desc(Some("Calibri"), 11.0 * k, false, false));
    let attrs = fonts::no_hyphens();
    let mut at = 0u32;
    for t in texts {
        let end = at + t.text.len() as u32;
        let put = |mut a: pango::Attribute| {
            a.set_start_index(at);
            a.set_end_index(end);
            attrs.insert(a);
        };
        let size = f64::from(if t.size > 0.0 { t.size } else { 11.0 }) * k * if t.rise == 0 { 1.0 } else { 0.65 };
        put(pango::AttrFontDesc::new(&fonts::desc(Some(t.font.as_deref().unwrap_or("Calibri")), size, t.bold, t.italic)).into());
        if t.underline {
            put(pango::AttrInt::new_underline(pango::Underline::SingleLine).into());
        }
        if t.strike {
            put(pango::AttrInt::new_strikethrough(true).into());
        }
        if t.rise != 0 {
            put(pango::AttrInt::new_rise(fonts::units(size * if t.rise > 0 { 0.5 } else { -0.2 })).into());
        }
        if t.color != 0 {
            let c = |s: u32| ((t.color >> s) & 255) as u16 * 257;
            put(pango::AttrColor::new_foreground(c(16), c(8), c(0)).into());
        }
        at = end;
    }
    l.set_attributes(Some(&attrs));
    l
}

impl Pages for SheetPages {
    fn count(&self) -> usize {
        self.paper.parts.len()
    }
    fn size(&self, page: usize) -> (f64, f64) {
        self.paper.parts.get(page).map_or((595.3, 841.9), |p| self.paper.sheets[p.sheet].setup.size)
    }
    fn draw(&mut self, cr: &Context, page: usize) {
        let Some(part) = self.paper.parts.get(page) else { return };
        let (w, h) = self.size(page);
        cr.fill_rect(0.0, 0.0, w, h, 0xFFFF_FFFF);
        let pieces = self.paper.pieces(page);
        let p = &self.paper.sheets[part.sheet];
        let k = p.scale * PT;
        for q in &pieces {
            let (x, y) = (p.grid.cols.pos(q.c1), p.grid.rows.pos(q.r1));
            let v = documents_core::sheet_grid::View { x, y, w: q.w / k, h: q.h / k, zoom: 1.0, headers: false };
            cr.saved(|cr| {
                cr.translate(q.x, q.y);
                cr.scale(k, k);
                cr.rectangle(-1.0, -1.0, v.w + 2.0, v.h + 2.0);
                cr.clip();
                self.painter.paint(cr, &self.book, p.sheet, &p.grid, &v, &Look::PRINT);
            });
        }
        if p.setup.heads {
            self.heads(cr, page, &pieces);
        }
        self.banners(cr, page);
    }
    fn named(&mut self, file: &str, folder: &str) {
        self.facts.file = file.into();
        self.facts.folder = folder.into();
    }
}

/// The pages as a PDF file.
pub fn pdf(pages: &mut dyn Pages, title: &str) -> Result<Vec<u8>, String> {
    let e = |e: cairo::Error| format!("The PDF could not be made: {e}");
    let first = pages.size(0);
    let surface = PdfSurface::for_stream(first.0, first.1, Vec::new()).map_err(e)?;
    let _ = surface.set_metadata(cairo::PdfMetadata::Title, title);
    let _ = surface.set_metadata(cairo::PdfMetadata::Creator, "Voffice");
    let cr = Context::new(&surface).map_err(e)?;
    for i in 0..pages.count() {
        let (w, h) = pages.size(i);
        surface.set_size(w, h).map_err(e)?;
        let _ = cr.save();
        pages.draw(&cr, i);
        let _ = cr.restore();
        cr.status().map_err(e)?;
        cr.show_page().map_err(e)?;
    }
    drop(cr);
    let out = surface.finish_output_stream().map_err(|e| format!("The PDF could not be made: {}", e.error))?;
    out.downcast::<Vec<u8>>().map(|b| *b).map_err(|_| "The PDF could not be made".into())
}
