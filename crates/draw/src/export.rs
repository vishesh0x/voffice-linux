//! Pages for printing and PDF files, for every kind of document.

use crate::ink::Ink;
use crate::sheet::{self, Look, Painter};
use documents_core::sheet_grid::{self, Grid, PagePart};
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
}

pub struct DocPages {
    doc: Doc,
    layout: DocLayout,
}

impl DocPages {
    /// Printed pages show the text with its tracked changes accepted.
    pub fn new(doc: &Doc) -> DocPages {
        let doc = doc.accepted().into_owned();
        let layout = Layouter::default().run(&doc, View { show_changes: false }, None);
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

/// Sheets on A4 pages: columns that do not fit go on further pages, after all rows of the first columns.
pub struct SheetPages {
    book: Book,
    grids: Vec<(usize, Grid)>,
    parts: Vec<PagePart>,
    painter: Painter,
    size: (f64, f64),
}

const MARGIN: f64 = 36.0;
/// Sheet pixels to points.
const K: f64 = 0.75;

impl SheetPages {
    /// `sheets`: which sheets, in order.
    pub fn new(book: Book, sheets: &[usize]) -> SheetPages {
        let mut out = SheetPages { grids: Vec::new(), parts: Vec::new(), painter: Painter::default(), size: (595.3, 841.9), book };
        let room = |w: f64, h: f64| ((w - 2.0 * MARGIN) / K, (h - 2.0 * MARGIN) / K);
        let (short, long) = out.size;
        let paper = sheet_grid::paper(&out.book, sheets, room(short, long), room(long, short), &mut sheet::measure);
        if paper.landscape {
            out.size = (long, short);
        }
        out.parts = paper.parts;
        out.grids = paper.grids;
        // Printed sheets have no frozen part.
        for s in &mut out.book.sheets {
            s.freeze_rows = 0;
            s.freeze_cols = 0;
        }
        out
    }
}

impl Pages for SheetPages {
    fn count(&self) -> usize {
        self.parts.len()
    }
    fn size(&self, _: usize) -> (f64, f64) {
        self.size
    }
    fn draw(&mut self, cr: &Context, page: usize) {
        let Some(&PagePart { grid: k, r1, r2, c1, c2 }) = self.parts.get(page) else { return };
        let (i, g) = &self.grids[k];
        let (x, y) = (g.cols.pos(c1), g.rows.pos(r1));
        let v = sheet_grid::View { x, y, w: g.cols.pos(c2 + 1) - x, h: g.rows.pos(r2 + 1) - y, zoom: 1.0, headers: false };
        cr.fill_rect(0.0, 0.0, self.size.0, self.size.1, 0xFFFF_FFFF);
        cr.saved(|cr| {
            cr.translate(MARGIN, MARGIN);
            cr.scale(K, K);
            cr.rectangle(-1.0, -1.0, v.w + 2.0, v.h + 2.0);
            cr.clip();
            self.painter.paint(cr, &self.book, *i, g, &v, &Look::PRINT);
        });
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
