//! The PDF view: pages, text selection, marks, drawing, form fields, and the lists at the side.

mod commands;
mod dialogs;
mod fields;
mod panel;
mod redact;
pub mod render;
mod tools;

use crate::i18n::t;
use crate::tf;
use crate::brand;
use crate::canvas::{Canvas, Reader};
use crate::editor::{Editor, Folio, Host, Query};
use crate::strip::{self, Strip, Zoom, PX};
use crate::ui::{self, Later};
use documents_core::edit::pdf::{At, Hit, PdfEdit};
use documents_core::pdf_annot::{AnnotInfo, AnnotKind, NewAnnot};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use render::{Ask, Part, Worker};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use voffice_draw::export::Pages;
use voffice_draw::ink::Ink;
use voffice_files::Content;

const TILE: i32 = 1024;
const MAX_TILES: usize = 160_000_000;

/// What a drag or a click on a page makes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Tool {
    Select,
    Pen,
    Marker,
    Eraser,
    Line,
    Arrow,
    Box,
    Ellipse,
    Text,
    Note,
    Sign,
    /// Marks areas that go for good.
    Redact,
}

pub struct PdfView {
    me: Weak<PdfView>,
    pub host: Rc<Host>,
    pub ed: RefCell<PdfEdit>,
    pub canvas: Canvas,
    overlay: gtk::Overlay,
    strip: RefCell<Strip>,
    pub sizes: RefCell<Vec<(f64, f64)>>,
    mode: Cell<Zoom>,
    /// Nobody picked a zoom in this window yet.
    auto: Cell<bool>,
    worker: RefCell<Option<Worker>>,
    /// The number of the file that the worker draws, and of the newest one.
    file: Cell<u64>,
    #[allow(clippy::type_complexity)]
    tiles: RefCell<HashMap<Part, (u64, gdk::Texture, u64)>>,
    asked: RefCell<HashSet<(u64, Part)>>,
    clock: Cell<u64>,
    pub actions: gio::SimpleActionGroup,
    pub tool: Cell<Tool>,
    pub ink: Cell<u32>,
    pub width: Cell<f32>,
    /// The stroke or the shape that is being drawn: its page and points.
    stroke: RefCell<Option<(usize, Vec<(f32, f32)>)>>,
    selecting: Cell<bool>,
    pub mark: RefCell<Option<AnnotInfo>>,
    /// A picture of a signature that waits for its place: straight RGBA, width, height.
    pub signature: RefCell<Option<(Vec<u8>, u32, u32)>>,
    fields: fields::Fields,
    pub areas: redact::Areas,
    tools: RefCell<Option<tools::Tools>>,
    pub panel: RefCell<Option<panel::Panel>>,
    hits: RefCell<Vec<(At, At)>>,
    hits_for: RefCell<Option<(Query, u64)>>,
    slow: Later,
}

impl PdfView {
    pub fn new(bytes: Vec<u8>, host: Rc<Host>) -> Result<Rc<PdfView>, String> {
        let ed = PdfEdit::new(bytes)?;
        let canvas = Canvas::new(gtk::AccessibleRole::TextBox, "PDF pages");
        canvas.update_property(&[gtk::accessible::Property::ReadOnly(true), gtk::accessible::Property::MultiLine(true)]);
        let overlay = gtk::Overlay::builder().child(&canvas.scroller()).hexpand(true).vexpand(true).build();
        let sizes = render::sizes(ed.bytes());
        let v = Rc::new_cyclic(|me| PdfView {
            me: me.clone(),
            host,
            ed: RefCell::new(ed),
            canvas,
            overlay,
            strip: Default::default(),
            sizes: RefCell::new(sizes),
            mode: Cell::new(crate::settings::first_zoom()),
            auto: Cell::new(true),
            worker: RefCell::new(None),
            file: Cell::new(1),
            tiles: Default::default(),
            asked: Default::default(),
            clock: Cell::new(0),
            actions: gio::SimpleActionGroup::new(),
            tool: Cell::new(Tool::Select),
            ink: Cell::new(0xC4421A),
            width: Cell::new(2.0),
            stroke: RefCell::new(None),
            selecting: Cell::new(false),
            mark: RefCell::new(None),
            signature: RefCell::new(None),
            fields: fields::Fields::default(),
            areas: Default::default(),
            tools: RefCell::new(None),
            panel: RefCell::new(None),
            hits: Default::default(),
            hits_for: Default::default(),
            slow: Later::default(),
        });
        v.fix_sizes();
        let me = v.me.clone();
        let w = Worker::new(move |file, part, t| {
            if let Some(v) = me.upgrade() {
                v.got(file, part, t);
            }
        });
        w.ask(Ask::File(1, v.ed.borrow().bytes().clone()));
        v.worker.replace(Some(w));
        v.connect();
        fields::connect(&v);
        v.overlay.add_overlay(&redact::add_bar(&v));
        commands::add(&v);
        v.tools.replace(Some(tools::Tools::new(&v)));
        v.panel.replace(Some(panel::Panel::new(&v)));
        v.set_strip();
        v.read_later();
        v.sync();
        Ok(v)
    }

    /// The drawing program and the core can count other pages in a damaged file; the core's count holds.
    fn fix_sizes(&self) {
        let n = self.ed.borrow().pages();
        let mut s = self.sizes.borrow_mut();
        let last = s.last().copied().unwrap_or((595.0, 842.0));
        s.resize(n, last);
    }

    /// Reads the text of all pages on another thread, so that the first search is quick.
    fn read_later(&self) {
        let me = self.me.clone();
        self.slow.run(600, move || {
            let Some(v) = me.upgrade() else { return };
            let (bytes, rev) = {
                let e = v.ed.borrow();
                (e.bytes().clone(), e.revision())
            };
            let me = v.me.clone();
            glib::spawn_future_local(async move {
                let l = gio::spawn_blocking(move || documents_core::pdf_text::pages_text(&bytes)).await;
                if let (Some(v), Ok(Ok(l))) = (me.upgrade(), l) {
                    v.ed.borrow_mut().texts_from(rev, l);
                }
            });
        });
    }

    // ---------------------------------------------------------------- pictures of the pages

    /// Asks for a part of a page. Gives the newest picture that is there, also an older one.
    pub fn part(&self, p: Part) -> Option<gdk::Texture> {
        let now = self.clock.get() + 1;
        self.clock.set(now);
        let mut tiles = self.tiles.borrow_mut();
        let file = self.file.get();
        let have = tiles.get_mut(&p).map(|t| {
            t.2 = now;
            (t.0, t.1.clone())
        });
        if have.as_ref().is_none_or(|h| h.0 != file) && self.asked.borrow_mut().insert((file, p)) {
            if let Some(w) = &*self.worker.borrow() {
                w.ask(Ask::Part(file, p));
            }
        }
        have.map(|h| h.1)
    }

    fn got(&self, file: u64, p: Part, t: gdk::Texture) {
        self.asked.borrow_mut().remove(&(file, p));
        if file != self.file.get() {
            return;
        }
        let mut tiles = self.tiles.borrow_mut();
        tiles.insert(p, (file, t, self.clock.get()));
        let bytes: usize = tiles.values().map(|t| t.1.width() as usize * t.1.height() as usize * 4).sum();
        if bytes > MAX_TILES {
            let mut ages: Vec<u64> = tiles.values().map(|t| t.2).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 2];
            tiles.retain(|_, t| t.2 > cut);
        }
        drop(tiles);
        self.canvas.queue_draw();
        if let Some(p) = &*self.panel.borrow() {
            p.redraw();
        }
    }

    // ---------------------------------------------------------------- changes

    /// Runs a step and shows the result. A step that fails says why.
    pub fn edit(&self, f: impl FnOnce(&mut PdfEdit) -> Result<(), String>) -> bool {
        let (rev, n) = {
            let e = self.ed.borrow();
            (e.revision(), e.pages())
        };
        let r = f(&mut self.ed.borrow_mut());
        let (now, pages) = {
            let e = self.ed.borrow();
            (e.revision(), e.pages())
        };
        if now != rev {
            self.changed(n != pages);
        } else {
            self.sync();
        }
        match r {
            Ok(()) => true,
            Err(e) => {
                self.host.say(&e);
                false
            }
        }
    }

    /// `pages`: the pages are not the same ones any more, so older pictures are wrong.
    pub fn changed(&self, pages: bool) {
        let file = self.file.get() + 1;
        self.file.set(file);
        self.asked.borrow_mut().clear();
        if let Some(w) = &*self.worker.borrow() {
            w.ask(Ask::File(file, self.ed.borrow().bytes().clone()));
        }
        let sizes = render::sizes(self.ed.borrow().bytes());
        let other = *self.sizes.borrow() != sizes;
        self.sizes.replace(sizes);
        self.fix_sizes();
        if pages || other {
            self.tiles.borrow_mut().clear();
        }
        self.mark.replace(None);
        if pages {
            self.fields.now.set(None);
            // The marks belong to other pages now.
            self.areas.list.borrow_mut().clear();
        }
        self.set_strip();
        self.sync();
        if let Some(p) = &*self.panel.borrow() {
            p.refresh(self);
        }
        self.host.changed();
        self.read_later();
    }

    pub fn sync(&self) {
        if let Some(t) = &*self.tools.borrow() {
            t.sync(self);
        }
        fields::place(self);
        redact::sync(self);
        self.canvas.queue_draw();
        self.host.folio();
    }

    pub fn set_tool(&self, t: Tool) {
        self.tool.set(t);
        self.stroke.replace(None);
        if t != Tool::Select {
            self.mark.replace(None);
            let mut e = self.ed.borrow_mut();
            e.anchor = e.head;
        }
        self.canvas.set_cursor_from_name(Some(match t {
            Tool::Select => "default",
            Tool::Text => "text",
            Tool::Eraser => "cell",
            _ => "crosshair",
        }));
        self.sync();
        self.canvas.grab_focus();
    }

    // ---------------------------------------------------------------- places

    fn percent(&self) -> f64 {
        let (w, h) = strip::usual(&self.sizes.borrow());
        let (vw, vh) = (f64::from(self.canvas.width().max(200)), f64::from(self.canvas.height().max(200)));
        match self.mode.get() {
            Zoom::Width => ((vw - 2.0 * strip::PAD) / (w * PX) * 100.0).clamp(10.0, 500.0),
            Zoom::Page => ((vw - 2.0 * strip::PAD) / (w * PX)).min((vh - 2.0 * strip::PAD) / (h * PX)).clamp(0.1, 5.0) * 100.0,
            Zoom::Percent(p) => p,
            _ => 100.0,
        }
    }

    fn set_strip(&self) {
        let s = Strip::new(self.sizes.borrow().clone(), self.percent() / 100.0 * PX);
        let size = (s.width, s.height);
        self.strip.replace(s);
        self.canvas.set_pages(size.0, size.1);
    }

    /// A page's box on the widget.
    pub fn page_box(&self, p: usize) -> (f64, f64, f64, f64) {
        let r = self.strip.borrow().rect(p, f64::from(self.canvas.width()));
        let (sx, sy) = self.canvas.scroll();
        (r.0 - sx, r.1 - sy, r.2, r.3)
    }

    /// The page under a point of the widget, and the place on it (0 to 1).
    fn at(&self, x: f64, y: f64) -> Option<(usize, f32, f32)> {
        let (sx, sy) = self.canvas.scroll();
        let s = self.strip.borrow();
        let (p, px, py) = s.at(x + sx, y + sy, f64::from(self.canvas.width()))?;
        let z = self.sizes.borrow()[p];
        Some((p, (px / z.0) as f32, (py / z.1) as f32))
    }

    pub fn page_now(&self) -> usize {
        let (_, y) = self.canvas.scroll();
        self.strip.borrow().current(y, f64::from(self.canvas.height()))
    }

    /// Shows a page, or a place on it (0 to 1 from its top).
    pub fn show_page(&self, p: usize, y: f64) {
        let p = p.min(self.ed.borrow().pages() - 1);
        self.ed.borrow_mut().page = p;
        let r = self.strip.borrow().rect(p, 0.0);
        self.canvas.scroll_to(self.canvas.scroll().0, (r.1 - strip::GAP / 2.0 + y * r.3).max(0.0));
        self.sync();
    }

    fn reveal(&self, a: At, b: At) {
        let l = self.ed.borrow_mut().boxes(a, if b.0 == a.0 && b.1 > a.1 { b } else { (a.0, a.1 + 1) });
        let Some(q) = l.first() else { return self.show_page(a.0, 0.0) };
        let r = self.strip.borrow().rect(a.0, f64::from(self.canvas.width()));
        self.canvas.reveal(r.0 + f64::from(q.l) * r.2, r.1 + f64::from(q.t) * r.3, f64::from(q.r - q.l) * r.2, f64::from(q.b - q.t) * r.3, 60.0);
    }

    // ---------------------------------------------------------------- drawing

    fn draw(&self, snap: &gtk::Snapshot, w: f64, h: f64) {
        let r = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        let (_, sy) = self.canvas.scroll();
        let vis: Vec<usize> = self.strip.borrow().visible(sy, sy + h).collect();
        let sf = f64::from(self.canvas.scale_factor());
        let edge = brand::color(if brand::high_contrast() { brand::RULE_STRONG } else { brand::RULE });
        for &p in &vis {
            let b = self.page_box(p);
            snap.append_color(&brand::rgba(0x1400_0000), &r(b.0, b.1 + 1.0, b.2, b.3 + 2.0));
            snap.append_color(&edge, &r(b.0 - 1.0, b.1 - 1.0, b.2 + 2.0, b.3 + 2.0));
            snap.append_color(&gdk::RGBA::WHITE, &r(b.0, b.1, b.2, b.3));
            snap.push_clip(&r(b.0, b.1, b.2, b.3));
            self.draw_page(snap, p, b, sf, (w, h));
            snap.pop();
        }
        let cr = snap.append_cairo(&r(0.0, 0.0, w, h));
        let red = 0xFF00_0000 | brand::now(brand::RED);
        let fill = |cr: &gtk::cairo::Context, p: usize, l: &[documents_core::pdf_text::Rect], c: u32| {
            let b = self.page_box(p);
            for q in l {
                cr.fill_rect(b.0 + f64::from(q.l) * b.2, b.1 + f64::from(q.t) * b.3, (f64::from(q.r - q.l) * b.2).max(1.5), f64::from(q.b - q.t) * b.3, c);
            }
        };
        let mut e = self.ed.borrow_mut();
        for (a, b) in self.hits.borrow().iter().filter(|h| vis.contains(&h.0 .0)) {
            let l = e.boxes(*a, *b);
            fill(&cr, a.0, &l, 0x70FF_B089);
        }
        if e.has_selection() {
            for &p in &vis {
                let l = e.selected_boxes(p);
                fill(&cr, p, &l, if self.canvas.has_focus() { 0x4CC4_421A } else { 0x30C4_421A });
            }
        }
        // Form fields have a light colour, so that a user sees where to type.
        let form = e.form();
        for f in form.1.iter().filter(|f| vis.contains(&f.page)) {
            if form.0.iter().any(|x| x.name == f.field && !x.read_only) {
                let b = self.page_box(f.page);
                cr.fill_rect(b.0 + f64::from(f.rect.0) * b.2, b.1 + f64::from(f.rect.1) * b.3, f64::from(f.rect.2 - f.rect.0) * b.2, f64::from(f.rect.3 - f.rect.1) * b.3, 0x2C2B_5BA6);
            }
        }
        // Notes have no picture of their own in most files.
        for m in e.marks().iter().filter(|m| m.kind == "Text" && vis.contains(&m.page)) {
            let b = self.page_box(m.page);
            let s = (f64::from(m.rect.2 - m.rect.0) * b.2).max(12.0);
            sticky(&cr, b.0 + f64::from(m.rect.0) * b.2, b.1 + f64::from(m.rect.1) * b.3, s, m.rgb);
        }
        if let Some(f) = self.fields.now.get().and_then(|k| form.1.get(k)).filter(|f| vis.contains(&f.page)) {
            let b = self.page_box(f.page);
            cr.frame_rect(b.0 + f64::from(f.rect.0) * b.2 - 2.0, b.1 + f64::from(f.rect.1) * b.3 - 2.0, f64::from(f.rect.2 - f.rect.0) * b.2 + 4.0, f64::from(f.rect.3 - f.rect.1) * b.3 + 4.0, 2.0, red);
        }
        if let Some(m) = &*self.mark.borrow() {
            let b = self.page_box(m.page);
            let q = (b.0 + f64::from(m.rect.0) * b.2, b.1 + f64::from(m.rect.1) * b.3, f64::from(m.rect.2 - m.rect.0) * b.2, f64::from(m.rect.3 - m.rect.1) * b.3);
            cr.frame_rect(q.0 - 3.0, q.1 - 3.0, q.2 + 6.0, q.3 + 6.0, 2.0, red);
        }
        drop(e);
        redact::draw(self, &cr, &vis, red);
        if let Some((p, pts)) = &*self.stroke.borrow() {
            self.draw_stroke(&cr, *p, pts);
        }
    }

    fn draw_page(&self, snap: &gtk::Snapshot, p: usize, b: (f64, f64, f64, f64), sf: f64, view: (f64, f64)) {
        let k = self.strip.borrow().zoom * sf;
        let scale = (k * 1024.0).round() as u32;
        let (pw, ph) = ((b.2 * sf).ceil() as i32, (b.3 * sf).ceil() as i32);
        // While a new size is drawn, an older picture of the page stands in for it.
        let old = self.tiles.borrow().iter().filter(|(q, _)| q.page == p && q.x == 0 && q.y == 0 && q.scale != scale && f64::from(q.w) + 2.0 >= self.sizes.borrow()[p].0 * f64::from(q.scale) / 1024.0 && f64::from(q.h) + 2.0 >= self.sizes.borrow()[p].1 * f64::from(q.scale) / 1024.0).max_by_key(|(q, _)| q.scale).map(|(_, t)| t.1.clone());
        if let Some(t) = old {
            snap.append_texture(&t, &graphene::Rect::new(b.0 as f32, b.1 as f32, b.2 as f32, b.3 as f32));
        }
        for r in 0..=(ph - 1) / TILE {
            for c in 0..=(pw - 1) / TILE {
                let (tw, th) = ((pw - c * TILE).min(TILE), (ph - r * TILE).min(TILE));
                let q = (b.0 + f64::from(c * TILE) / sf, b.1 + f64::from(r * TILE) / sf, f64::from(tw) / sf, f64::from(th) / sf);
                if q.0 > view.0 || q.1 > view.1 || q.0 + q.2 < 0.0 || q.1 + q.3 < 0.0 {
                    continue;
                }
                if let Some(t) = self.part(Part { page: p, scale, x: c * TILE, y: r * TILE, w: tw as u16, h: th as u16 }) {
                    snap.append_texture(&t, &graphene::Rect::new(q.0 as f32, q.1 as f32, q.2 as f32, q.3 as f32));
                }
            }
        }
    }

    fn draw_stroke(&self, cr: &gtk::cairo::Context, p: usize, pts: &[(f32, f32)]) {
        let b = self.page_box(p);
        let z = self.strip.borrow().zoom;
        let at = |q: (f32, f32)| (b.0 + f64::from(q.0) * b.2, b.1 + f64::from(q.1) * b.3);
        let (Some(first), Some(last)) = (pts.first().map(|q| at(*q)), pts.last().map(|q| at(*q))) else { return };
        let c = 0xFF00_0000 | self.ink.get();
        cr.set_line_width(f64::from(self.width.get()) * z);
        cr.color(c);
        match self.tool.get() {
            Tool::Pen | Tool::Marker | Tool::Eraser => {
                if self.tool.get() == Tool::Marker {
                    cr.set_line_width(f64::from(self.width.get()) * 6.0 * z);
                    cr.color(0x6600_0000 | self.ink.get());
                } else if self.tool.get() == Tool::Eraser {
                    cr.set_line_width(12.0);
                    cr.color(0x50A0_A0A0);
                }
                cr.set_line_cap(gtk::cairo::LineCap::Round);
                cr.set_line_join(gtk::cairo::LineJoin::Round);
                cr.move_to(first.0, first.1);
                pts.iter().for_each(|q| {
                    let q = at(*q);
                    cr.line_to(q.0, q.1);
                });
                let _ = cr.stroke();
            }
            Tool::Line | Tool::Arrow => {
                cr.move_to(first.0, first.1);
                cr.line_to(last.0, last.1);
                let _ = cr.stroke();
            }
            Tool::Ellipse => {
                let (w, h) = (last.0 - first.0, last.1 - first.1);
                if w.abs() > 1.0 && h.abs() > 1.0 {
                    cr.saved(|cr| {
                        cr.translate(first.0 + w / 2.0, first.1 + h / 2.0);
                        cr.scale(w.abs() / 2.0, h.abs() / 2.0);
                        cr.arc(0.0, 0.0, 1.0, 0.0, std::f64::consts::TAU);
                    });
                    let _ = cr.stroke();
                }
            }
            _ => {
                cr.rectangle(first.0.min(last.0), first.1.min(last.1), (last.0 - first.0).abs(), (last.1 - first.1).abs());
                let _ = cr.stroke();
            }
        }
    }

    // ---------------------------------------------------------------- mouse

    fn press(self: &Rc<Self>, n: i32, x: f64, y: f64, shift: bool) {
        fields::end(self);
        self.fields.now.set(None);
        self.canvas.grab_focus();
        let Some((p, fx, fy)) = self.at(x, y) else { return };
        self.ed.borrow_mut().page = p;
        let (cx, cy) = (fx.clamp(0.0, 0.98), fy.clamp(0.0, 0.98));
        match self.tool.get() {
            Tool::Select => {}
            Tool::Note => return dialogs::note(self, p, cx, cy),
            Tool::Text => return dialogs::text(self, p, cx, cy),
            Tool::Sign => return self.place_signature(p, cx, cy),
            t => {
                let at = if t == Tool::Redact { (fx.clamp(0.0, 1.0), fy.clamp(0.0, 1.0)) } else { (cx, cy) };
                self.stroke.replace(Some((p, vec![at])));
                return;
            }
        }
        let hit = self.ed.borrow_mut().hit(p, fx, fy);
        self.mark.replace(None);
        match hit {
            Hit::Field(f, w) => return fields::open(self, f, w),
            Hit::Mark(m) if n == 1 && !shift => {
                // A highlight lies over text, and its text can still be selected with a drag.
                self.mark.replace(Some(m));
            }
            Hit::Mark(m) => return dialogs::edit_mark(self, &m),
            Hit::Link(l) if n == 1 && !shift => {
                if !l.uri.is_empty() {
                    crate::window::open_link(self.host.window().as_ref(), &l.uri);
                } else if l.target >= 0 {
                    self.show_page(l.target as usize, 0.0);
                }
                return;
            }
            _ => {}
        }
        let at = self.ed.borrow_mut().place_at(p, fx, fy);
        {
            let mut e = self.ed.borrow_mut();
            match at {
                None => e.anchor = e.head,
                Some(at) => {
                    let (a, b) = match n {
                        1 => (at, at),
                        2 => e.word_at(at),
                        _ => e.line_at(at),
                    };
                    e.anchor = if shift { e.anchor } else { a };
                    e.head = b;
                }
            }
        }
        self.selecting.set(at.is_some());
        self.sync();
    }

    fn drag_to(&self, x: f64, y: f64) {
        if self.selecting.get() {
            let h = f64::from(self.canvas.height());
            if y < 0.0 || y > h {
                let (sx, sy) = self.canvas.scroll();
                self.canvas.scroll_to(sx, sy + if y < 0.0 { y.max(-40.0) } else { (y - h).min(40.0) });
            }
            if let Some((p, fx, fy)) = self.at(x, y) {
                let at = self.ed.borrow_mut().place_at(p, fx, fy);
                if let Some(at) = at {
                    self.ed.borrow_mut().head = at;
                    self.mark.replace(None);
                    self.canvas.queue_draw();
                }
            }
            return;
        }
        let mut s = self.stroke.borrow_mut();
        let Some((p, pts)) = &mut *s else { return };
        let b = self.page_box(*p);
        // A stroke stays on the page where it started.
        let q = (((x - b.0) / b.2).clamp(0.0, 1.0) as f32, ((y - b.1) / b.3).clamp(0.0, 1.0) as f32);
        if matches!(self.tool.get(), Tool::Pen | Tool::Marker | Tool::Eraser) || pts.len() < 2 {
            pts.push(q);
        } else {
            pts[1] = q;
        }
        drop(s);
        self.canvas.queue_draw();
    }

    fn drag_end(&self) {
        if self.selecting.replace(false) {
            let t = self.ed.borrow_mut().selected_text();
            if !t.is_empty() {
                self.canvas.primary_clipboard().set_text(&t);
            }
            self.sync();
            return;
        }
        let Some((p, pts)) = self.stroke.take() else { return };
        let tool = self.tool.get();
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        let far = (first.0 - last.0).abs() + (first.1 - last.1).abs() > 0.004;
        let base = NewAnnot { width: self.width.get(), rgb: self.ink.get(), ..Default::default() };
        let flat = |l: &[(f32, f32)]| l.iter().flat_map(|q| [q.0, q.1]).collect::<Vec<f32>>();
        if tool == Tool::Redact {
            return redact::drawn(self, p, first, last, far);
        }
        let rect = (first.0.min(last.0), first.1.min(last.1), first.0.max(last.0), first.1.max(last.1));
        let a = match tool {
            Tool::Pen => NewAnnot { kind: AnnotKind::Ink, points: flat(&thin(&pts)), ..base },
            Tool::Marker => NewAnnot { kind: AnnotKind::Ink, points: flat(&thin(&pts)), width: self.width.get() * 6.0, opacity: 0.45, multiply: true, ..base },
            Tool::Line | Tool::Arrow if far => NewAnnot { kind: AnnotKind::Line, points: flat(&[first, last]), arrow_end: tool == Tool::Arrow, ..base },
            Tool::Box if far => NewAnnot { kind: AnnotKind::Square, rect, ..base },
            Tool::Ellipse if far => NewAnnot { kind: AnnotKind::Circle, rect, ..base },
            Tool::Eraser => {
                let r = (6.0 / self.page_box(p).2) as f32;
                self.edit(|e| {
                    let mut bytes = e.bytes().as_ref().clone();
                    let mut gone = 0;
                    for q in thin(&pts) {
                        let (b, n) = documents_core::pdf_annot::erase_at(&bytes, p, q.0, q.1, r)?;
                        if n > 0 {
                            bytes = b;
                            gone += n;
                        }
                    }
                    if gone > 0 {
                        e.set(bytes);
                    }
                    Ok(())
                });
                return;
            }
            _ => {
                self.canvas.queue_draw();
                return;
            }
        };
        let who = crate::word::author();
        self.edit(|e| e.add(p, &a, &who));
    }

    fn place_signature(&self, p: usize, x: f32, y: f32) {
        let Some((data, w, h)) = self.signature.borrow().clone() else { return };
        let z = self.sizes.borrow()[p];
        // About 6 cm wide, with its middle at the click.
        let fw = (170.0 / z.0).min(0.6) as f32;
        let fh = (f64::from(fw) * z.0 * f64::from(h) / f64::from(w) / z.1) as f32;
        let (l, t) = ((x - fw / 2.0).clamp(0.0, 1.0 - fw), (y - fh / 2.0).clamp(0.0, (1.0 - fh).max(0.0)));
        let a = NewAnnot { kind: AnnotKind::Stamp, rect: (l, t, l + fw, t + fh), label: "Signature".into(), picture: Some((data, w, h)), ..Default::default() };
        let who = crate::word::author();
        if self.edit(|e| e.add(p, &a, &who)) {
            self.host.stamp("SIGNED");
            self.host.say("");
            self.set_tool(Tool::Select);
        }
    }

    // ---------------------------------------------------------------- keyboard

    fn key(self: &Rc<Self>, key: gdk::Key, m: gdk::ModifierType) -> bool {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        if m.contains(gdk::ModifierType::ALT_MASK) {
            return false;
        }
        use gdk::Key as K;
        let (sx, sy) = self.canvas.scroll();
        let h = f64::from(self.canvas.height());
        let by = |dx: f64, dy: f64| {
            self.canvas.scroll_to((sx + dx).max(0.0), (sy + dy).max(0.0));
            self.host.folio();
        };
        if shift && !matches!(key, K::Tab | K::ISO_Left_Tab | K::space | K::Delete) {
            let to = {
                let mut e = self.ed.borrow_mut();
                let at = e.head;
                match key {
                    K::Left => Some(e.beside(at, false, ctrl)),
                    K::Right => Some(e.beside(at, true, ctrl)),
                    K::Up => Some(e.vertical(at, false)),
                    K::Down => Some(e.vertical(at, true)),
                    K::Home => Some(if ctrl { (0, 0) } else { e.line_at(at).0 }),
                    K::End => Some(if ctrl { (e.pages() - 1, usize::MAX) } else { e.line_at(at).1 }),
                    _ => None,
                }
            };
            if let Some(to) = to {
                self.ed.borrow_mut().head = to;
                self.reveal(to, to);
                self.sync();
                return true;
            }
        }
        match key {
            K::Up | K::KP_Up => by(0.0, -48.0),
            K::Down | K::KP_Down => by(0.0, 48.0),
            K::Left | K::KP_Left => by(-48.0, 0.0),
            K::Right | K::KP_Right => by(48.0, 0.0),
            K::Page_Down | K::KP_Page_Down if ctrl => self.show_page(self.page_now() + 1, 0.0),
            K::Page_Up | K::KP_Page_Up if ctrl => self.show_page(self.page_now().saturating_sub(1), 0.0),
            K::Page_Down | K::KP_Page_Down => by(0.0, h * 0.9),
            K::Page_Up | K::KP_Page_Up => by(0.0, -h * 0.9),
            K::space | K::Return | K::KP_Enter if !shift && !ctrl && self.mark.borrow().is_none() && fields::key(self) => {}
            K::space => by(0.0, if shift { -h * 0.9 } else { h * 0.9 }),
            K::Home | K::KP_Home => self.show_page(0, 0.0),
            K::End | K::KP_End => self.show_page(usize::MAX, 0.0),
            K::Delete | K::KP_Delete | K::BackSpace => {
                let m = self.mark.take();
                let Some(m) = m else { return false };
                self.edit(|e| e.delete_mark(&m));
            }
            K::Return | K::KP_Enter => {
                let m = self.mark.borrow().clone();
                let Some(m) = m else { return false };
                dialogs::edit_mark(self, &m);
            }
            K::Escape => {
                if self.tool.get() != Tool::Select {
                    self.set_tool(Tool::Select);
                } else if self.mark.take().is_none() && !self.ed.borrow().has_selection() {
                    return false;
                }
                let mut e = self.ed.borrow_mut();
                e.anchor = e.head;
                drop(e);
                self.sync();
            }
            K::Tab | K::KP_Tab | K::ISO_Left_Tab if !ctrl => return fields::next(self, !(shift || key == K::ISO_Left_Tab)),
            K::Menu => self.menu(40.0, 40.0),
            _ => return false,
        }
        true
    }

    fn connect(self: &Rc<PdfView>) {
        let c = &self.canvas;
        let me = self.me.clone();
        c.on_draw(move |s, w, h| {
            if let Some(v) = me.upgrade() {
                v.draw(s, w, h);
            }
        });
        let me = self.me.clone();
        c.on_resize(move |w, _| {
            if let Some(v) = me.upgrade() {
                if v.auto.get() {
                    v.mode.set(crate::settings::first_zoom_in(strip::usual(&v.sizes.borrow()).0, w));
                    v.set_strip();
                }
                if matches!(v.mode.get(), Zoom::Width | Zoom::Page) {
                    v.set_strip();
                }
                let me = v.me.clone();
                glib::idle_add_local_once(ui::weak(&me, |v| v.host.folio()));
            }
        });
        let me = self.me.clone();
        c.on_zoom(move |f, x, y| {
            if let Some(v) = me.upgrade() {
                v.zoom_at(Zoom::Percent((v.percent() * f).clamp(10.0, 500.0)), x, y);
            }
        });
        c.set_reader(self.clone());
        if let Some(s) = self.overlay.child().and_downcast::<gtk::ScrolledWindow>() {
            let me = self.me.clone();
            s.vadjustment().connect_value_changed(move |_| {
                let me = me.clone();
                glib::idle_add_local_once(ui::weak(&me, |v| {
                    fields::place(v);
                    v.host.folio();
                    if let Some(p) = &*v.panel.borrow() {
                        p.follow(v);
                    }
                }));
            });
        }
        let k = gtk::EventControllerKey::new();
        let me = self.me.clone();
        k.connect_key_pressed(move |_, key, _, m| me.upgrade().is_some_and(|v| v.key(key, m)).into());
        c.add_controller(k);
        let click = gtk::GestureClick::builder().button(0).build();
        let me = self.me.clone();
        click.connect_pressed(move |g, n, x, y| {
            let Some(v) = me.upgrade() else { return };
            match g.current_button() {
                1 => v.press(n, x, y, g.current_event_state().contains(gdk::ModifierType::SHIFT_MASK)),
                3 => {
                    v.canvas.grab_focus();
                    if let Some((p, fx, fy)) = v.at(x, y) {
                        v.ed.borrow_mut().page = p;
                        if let Hit::Mark(m) = v.ed.borrow_mut().hit(p, fx, fy) {
                            v.mark.replace(Some(m));
                        }
                        v.sync();
                    }
                    v.menu(x, y);
                }
                _ => {}
            }
        });
        let me = self.me.clone();
        click.connect_released(move |g, _, _, _| {
            if let Some(v) = me.upgrade().filter(|_| g.current_button() == 1) {
                v.drag_end();
            }
        });
        c.add_controller(click);
        let drag = gtk::GestureDrag::new();
        let me = self.me.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            if let (Some(v), Some((x, y))) = (me.upgrade(), g.start_point()) {
                if dx.abs() + dy.abs() > 2.0 {
                    v.drag_to(x + dx, y + dy);
                }
            }
        });
        let me = self.me.clone();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(v) = me.upgrade() {
                v.drag_end();
            }
        });
        c.add_controller(drag);
        let mv = gtk::EventControllerMotion::new();
        let me = self.me.clone();
        mv.connect_motion(move |_, x, y| {
            let Some(v) = me.upgrade().filter(|v| v.tool.get() == Tool::Select) else { return };
            let hit = v.at(x, y).map(|(p, fx, fy)| v.ed.borrow_mut().hit(p, fx, fy)).unwrap_or(Hit::Nothing);
            let (name, tip) = match &hit {
                Hit::Field(f, _) => {
                    let form = v.ed.borrow_mut().form();
                    let f = &form.0[*f];
                    let kind = matches!(f.kind, documents_core::pdf_forms::FieldKind::Text);
                    (if kind { "text" } else { "pointer" }, Some(f.alt_name.clone()))
                }
                Hit::Link(l) => ("pointer", Some(if l.uri.is_empty() { tf!("Page {a}", a = l.target + 1) } else { l.uri.clone() })),
                Hit::Mark(m) => ("pointer", (!m.contents.is_empty()).then(|| if m.author.is_empty() { m.contents.clone() } else { format!("{}: {}", m.author, m.contents) })),
                Hit::Text(_) => ("text", None),
                Hit::Nothing => ("default", None),
            };
            v.canvas.set_cursor_from_name(Some(name));
            v.canvas.set_tooltip_text(tip.filter(|t| !t.is_empty()).as_deref());
        });
        c.add_controller(mv);
    }

    fn menu(&self, x: f64, y: f64) {
        let mut items: Vec<(&str, &str)> = Vec::new();
        if self.mark.borrow().is_some() {
            items.extend([("Edit the comment…", "ed.mark-edit"), ("Delete the mark", "ed.mark-delete"), ("", "")]);
        }
        if self.ed.borrow().has_selection() {
            items.extend([("Copy", "ed.copy"), ("Highlight", "ed.highlight"), ("Underline", "ed.underline"), ("Strike out", "ed.strike"), ("Mark to remove for good", "ed.redact"), ("", "")]);
        }
        items.extend([("Select all", "ed.select-all"), ("Copy the page as a picture", "ed.copy-page"), ("", "")]);
        items.extend(tools::PAGE);
        ui::context_menu(&self.canvas, x, y, &ui::menu(&items));
    }

    fn zoom_at(&self, z: Zoom, x: f64, y: f64) {
        let old = self.strip.borrow().zoom;
        let (sx, sy) = self.canvas.scroll();
        let narrow = self.strip.borrow().width <= f64::from(self.canvas.width());
        self.mode.set(z);
        self.auto.set(false);
        self.set_strip();
        let k = self.strip.borrow().zoom / old;
        // Pages that did fill no more than the window stay in the middle.
        let sx = if narrow { self.canvas.scroll().0 } else { (sx + x) * k - x };
        self.canvas.scroll_to(sx, (sy + y) * k - y);
        fields::place(self);
        self.host.folio();
    }

    pub fn commit_now(&self) {
        fields::end(self);
    }

    /// Shows a box on a page (0 to 1).
    pub fn reveal_box(&self, p: usize, q: (f32, f32, f32, f32)) {
        let r = self.strip.borrow().rect(p, f64::from(self.canvas.width()));
        self.canvas.reveal(r.0 + f64::from(q.0) * r.2, r.1 + f64::from(q.1) * r.3, f64::from(q.2 - q.0) * r.2, f64::from(q.3 - q.1) * r.3, 60.0);
    }

    /// Moves pages so that they start before page `to`.
    pub fn move_pages(&self, l: &[usize], to: usize) {
        if self.edit(|e| e.move_pages(l, to)) {
            let p = self.ed.borrow().page;
            if let Some(s) = &*self.panel.borrow() {
                s.pick(p..p + l.len());
            }
            self.show_page(p, 0.0);
        }
    }

    pub fn copy(&self) {
        let t = self.ed.borrow_mut().selected_text();
        if !t.is_empty() {
            self.canvas.clipboard().set_text(&t);
        }
    }
}

/// A little speech box in the colour of the note.
fn sticky(cr: &gtk::cairo::Context, x: f64, y: f64, s: f64, rgb: u32) {
    let _ = cr.save();
    cr.translate(x, y);
    cr.scale(s / 20.0, s / 20.0);
    cr.move_to(1.5, 1.5);
    for p in [(18.5, 1.5), (18.5, 14.0), (10.0, 14.0), (5.0, 18.5), (5.0, 14.0), (1.5, 14.0)] {
        cr.line_to(p.0, p.1);
    }
    cr.close_path();
    cr.color(0xFF00_0000 | rgb);
    let _ = cr.fill_preserve();
    cr.color(0xFF3A_3428);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    cr.set_line_width(1.2);
    let _ = cr.stroke();
    cr.segment(5.0, 5.5, 15.0, 5.5, 1.3, 0xFF3A_3428);
    cr.segment(5.0, 9.5, 12.0, 9.5, 1.3, 0xFF3A_3428);
    let _ = cr.restore();
}

/// Points that are almost on the same place add nothing to a stroke.
fn thin(l: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(l.len());
    for q in l {
        if out.last().is_none_or(|p| (p.0 - q.0).hypot(p.1 - q.1) > 0.0015) {
            out.push(*q);
        }
    }
    if out.len() == 1 {
        out.push((out[0].0 + 0.0005, out[0].1));
    }
    out
}

/// The pages of the file for the printer, as pictures of 300 dots per inch.
struct PdfPages {
    bytes: Arc<Vec<u8>>,
    sizes: Vec<(f64, f64)>,
}

impl Pages for PdfPages {
    fn count(&self) -> usize {
        self.sizes.len()
    }
    fn size(&self, page: usize) -> (f64, f64) {
        self.sizes[page]
    }
    fn draw(&mut self, cr: &gtk::cairo::Context, page: usize) {
        let (w, h) = self.sizes[page];
        if let Some(s) = render::print(&self.bytes, page, (w, h)) {
            let _ = cr.save();
            cr.scale(w / f64::from(s.width()), h / f64::from(s.height()));
            if cr.set_source_surface(&s, 0.0, 0.0).is_ok() {
                let _ = cr.paint();
            }
            let _ = cr.restore();
        }
    }
}

impl Reader for PdfView {
    fn text(&self) -> String {
        let mut e = self.ed.borrow_mut();
        let p = e.page;
        e.text(p).text()
    }
    fn caret(&self) -> u32 {
        let e = self.ed.borrow();
        if e.head.0 == e.page { e.head.1 as u32 } else { 0 }
    }
    fn selection(&self) -> Option<(u32, u32)> {
        let e = self.ed.borrow();
        (e.anchor.0 == e.page && e.head.0 == e.page && e.anchor != e.head).then(|| (e.anchor.1.min(e.head.1) as u32, e.anchor.1.max(e.head.1) as u32))
    }
}

impl Editor for PdfView {
    fn view(&self) -> gtk::Widget {
        self.overlay.clone().upcast()
    }
    fn tools(&self) -> Option<gtk::Widget> {
        self.tools.borrow().as_ref().map(|t| t.root.clone())
    }
    fn side(&self) -> Option<gtk::Widget> {
        self.panel.borrow().as_ref().map(|p| p.root.clone())
    }
    fn side_first(&self) -> bool {
        self.ed.borrow().pages() > 1
    }
    fn actions(&self) -> gio::SimpleActionGroup {
        self.actions.clone()
    }
    fn commit(&self) {
        fields::end(self);
    }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) {
        let b = self.ed.borrow().bytes().as_ref().clone();
        f(&mut Content::Pdf(b));
    }
    fn revision(&self) -> u64 {
        self.ed.borrow().revision()
    }
    fn undo(&self) {
        fields::end(self);
        if self.ed.borrow_mut().undo() {
            self.changed(true);
        }
    }
    fn redo(&self) {
        fields::end(self);
        if self.ed.borrow_mut().redo() {
            self.changed(true);
        }
    }
    fn can(&self) -> (bool, bool) {
        let e = self.ed.borrow();
        (e.can_undo(), e.can_redo())
    }
    fn zoom(&self, z: Zoom) {
        let now = self.percent();
        let z = match z {
            Zoom::In => Zoom::Percent(strip::step(now, true)),
            Zoom::Out => Zoom::Percent(strip::step(now, false)),
            z => z,
        };
        self.zoom_at(z, f64::from(self.canvas.width()) / 2.0, f64::from(self.canvas.height()) / 3.0);
    }
    fn folio(&self) -> Folio {
        Folio { place: tf!("Page {a} of {b}", a = self.page_now() + 1, b = self.ed.borrow().pages()), count: String::new(), zoom: self.percent() }
    }
    fn go(&self, place: &str) {
        if let Ok(n) = place.trim().parse::<usize>() {
            self.show_page(n.max(1) - 1, 0.0);
        }
    }
    fn find(&self, q: &Query, step: i32) -> (usize, usize) {
        let rev = self.ed.borrow().revision();
        let now = Some((q.clone(), rev));
        if *self.hits_for.borrow() != now {
            let l = self.ed.borrow_mut().find(&q.text, q.case, q.whole);
            self.hits.replace(l);
            self.hits_for.replace(now);
        }
        let hits = self.hits.borrow().clone();
        self.canvas.queue_draw();
        if hits.is_empty() {
            return (0, 0);
        }
        let (a, b) = {
            let e = self.ed.borrow();
            (e.anchor.min(e.head), e.anchor.max(e.head))
        };
        // Without a selection, the search starts on the page that shows.
        let from = if a == b { (self.page_now(), 0) } else { a };
        let at = hits.iter().position(|h| *h == (a, b));
        let k = match (step, at) {
            (0, Some(k)) => k,
            (s, Some(k)) if s > 0 => (k + 1) % hits.len(),
            (_, Some(k)) => (k + hits.len() - 1) % hits.len(),
            (s, None) if s < 0 => hits.iter().rposition(|h| h.0 <= from).unwrap_or(hits.len() - 1),
            _ => hits.iter().position(|h| h.0 >= from).unwrap_or(0),
        };
        {
            let mut e = self.ed.borrow_mut();
            (e.anchor, e.head) = hits[k];
            e.page = hits[k].0 .0;
        }
        self.reveal(hits[k].0, hits[k].1);
        self.sync();
        (k + 1, hits.len())
    }
    fn pages(&self) -> Result<Box<dyn Pages>, String> {
        self.commit();
        Ok(Box::new(PdfPages { bytes: self.ed.borrow().bytes().clone(), sizes: self.sizes.borrow().clone() }))
    }
    fn own_pdf(&self) -> Option<Vec<u8>> {
        self.commit();
        Some(self.ed.borrow().bytes().as_ref().clone())
    }
    fn focus(&self) {
        self.canvas.grab_focus();
    }
    fn restyle(&self) {
        self.canvas.queue_draw();
    }
    fn notes(&self) -> Vec<(String, Option<(String, String)>)> {
        let b = self.ed.borrow().bytes().clone();
        let mut out = Vec::new();
        if documents_core::pdf_forms::has_xfa(&b).unwrap_or(false) && self.ed.borrow_mut().form().0.is_empty() {
            out.push((t("This file has a form of an old kind (XFA) that Voffice cannot fill in.").into_owned(), None));
        }
        out
    }
}
