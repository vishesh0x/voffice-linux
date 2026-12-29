//! The slides view: the slide with its handles, the text on it, the list of slides, the notes, the keyboard and the mouse.

mod commands;
mod dialogs;
mod places;
mod presenter;
mod show;
mod thumbs;
mod tools;

use crate::tf;
use crate::i18n::t;
use crate::brand;
use crate::canvas::{Canvas, Reader};
use crate::editor::{Editor, Folio, Host, Query};
use crate::strip::{self, Zoom};
use crate::ui;
use documents_core::edit::deck::{Clip, DeckEdit, TYPING};
use documents_core::file::deck::DeckFile;
use documents_core::slides::arrange::{self, Point, Rect};
use documents_core::slides::model::{ImageInput, SObject, SShape};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use voffice_draw::export::{DeckPages, Pages};
use voffice_draw::ink::Ink;
use voffice_draw::{slide as paint, slide_text};
use voffice_files::Content;

const PAD: f64 = 28.0;

/// What the next drag on the slide makes.
#[derive(Clone, PartialEq, Debug)]
pub enum Tool {
    Shape(String),
    /// (kind, end with an arrow)
    Line(String, bool),
    TextBox,
}

#[derive(Clone, Debug)]
enum Drag {
    None,
    /// The pointer went down on an object: (its boxes, first point). `moved` after the first real move.
    Move { boxes: Vec<(i32, Rect)>, from: (f32, f32), moved: bool },
    /// A handle: (boxes, the frame around them, turn of the only object, side, first point)
    Size { boxes: Vec<(i32, Rect)>, frame: Rect, turn: f32, side: (i32, i32), from: (f32, f32), keep: bool },
    /// An end of a line: (object, the end that stays, whether the first end moves)
    End { id: i32, stay: Point, first: bool },
    Turn { id: i32, frame: Rect },
    Text,
    /// A frame that selects what is in it.
    Frame { from: (f32, f32) },
    Draw { tool: Tool, from: (f32, f32) },
}

/// How the slide looks while a drag goes on; the file changes at its end.
#[derive(Clone, Debug, Default)]
struct Preview {
    boxes: Vec<(i32, Rect, Rect)>,
    turn: Option<(i32, f32)>,
    line: Option<(i32, Point, Point)>,
    frame: Option<Rect>,
    guides: Vec<arrange::Guide>,
}

pub struct DeckView {
    me: Weak<DeckView>,
    pub host: Rc<Host>,
    pub ed: RefCell<DeckEdit>,
    pub canvas: Canvas,
    root: gtk::Paned,
    pub notes: gtk::TextView,
    notes_quiet: Cell<bool>,
    pub actions: gio::SimpleActionGroup,
    mode: Cell<Zoom>,
    im: gtk::IMMulticontext,
    preedit: RefCell<String>,
    caret_on: Cell<bool>,
    blink: RefCell<Option<glib::SourceId>>,
    goal: Cell<Option<f64>>,
    tool: RefCell<Option<Tool>>,
    drag: RefCell<Drag>,
    /// A click on text that was selected already: it opens when the button is up.
    again: Cell<Option<(i32, f64, f64)>>,
    preview: RefCell<Preview>,
    /// The slide as it was drawn last, with all that decides how it looks.
    #[allow(clippy::type_complexity)]
    picture: RefCell<Option<((u64, usize, i32, i32), gdk::Texture)>>,
    /// Goes up for each slide whose picture in the list must be made again.
    pub stamps: RefCell<Vec<u64>>,
    tools: RefCell<Option<tools::Tools>>,
    pub thumbs: RefCell<Option<thumbs::Thumbs>>,
    #[allow(clippy::type_complexity)]
    hits: RefCell<Vec<(usize, usize, usize, usize, usize)>>,
    hits_for: RefCell<Option<(Query, u64)>>,
    last_rev: Cell<u64>,
}

thread_local! {
    static CLIP: RefCell<Option<(Clip, String)>> = const { RefCell::new(None) };
}

fn rect_of(o: &SObject) -> Rect {
    Rect::new(o.x, o.y, o.w, o.h)
}

fn is_line(o: &SObject, geom: &str) -> bool {
    matches!(o.kind.as_str(), "line" | "connector") || matches!(geom, "line" | "lineInv" | "straightConnector1") || geom.contains("Connector")
}

impl DeckView {
    pub fn new(file: DeckFile, host: Rc<Host>) -> Rc<DeckView> {
        let canvas = Canvas::new(gtk::AccessibleRole::TextBox, "Slide");
        canvas.update_property(&[gtk::accessible::Property::MultiLine(true)]);
        let ed = DeckEdit::new(file);
        let notes = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(8).bottom_margin(8).left_margin(14).right_margin(14).accepts_tab(false).build();
        ui::name(&notes, "Notes for the speaker");
        notes.add_css_class("slide-notes");
        notes.add_css_class("words");
        let hint = gtk::Label::builder().label(&*t("Notes for the speaker")).halign(gtk::Align::Start).valign(gtk::Align::Start).margin_start(14).margin_top(8).can_target(false).build();
        hint.add_css_class("words");
        hint.add_css_class("dim-label");
        let over = gtk::Overlay::builder().child(&gtk::ScrolledWindow::builder().child(&notes).min_content_height(36).build()).build();
        over.add_overlay(&hint);
        let h = hint.clone();
        notes.buffer().connect_changed(move |b| h.set_visible(b.char_count() == 0));
        let root = gtk::Paned::builder().orientation(gtk::Orientation::Vertical).start_child(&canvas.scroller()).end_child(&over).resize_end_child(false).shrink_end_child(false).shrink_start_child(false).build();
        let count = ed.deck().slides.len();
        let v = Rc::new_cyclic(|me| DeckView {
            me: me.clone(),
            host,
            ed: RefCell::new(ed),
            canvas,
            root,
            notes,
            notes_quiet: Cell::new(false),
            actions: gio::SimpleActionGroup::new(),
            mode: Cell::new(Zoom::Page),
            im: gtk::IMMulticontext::new(),
            preedit: Default::default(),
            caret_on: Cell::new(true),
            blink: RefCell::new(None),
            goal: Cell::new(None),
            tool: RefCell::new(None),
            drag: RefCell::new(Drag::None),
            again: Cell::new(None),
            preview: Default::default(),
            picture: RefCell::new(None),
            stamps: RefCell::new((1..=count as u64).collect()),
            tools: RefCell::new(None),
            thumbs: RefCell::new(None),
            hits: Default::default(),
            hits_for: Default::default(),
            last_rev: Cell::new(0),
        });
        v.connect();
        commands::add(&v);
        v.notes_show(true);
        v.tools.replace(Some(tools::Tools::new(&v)));
        v.thumbs.replace(Some(thumbs::Thumbs::new(&v)));
        v.show_notes();
        v.sync();
        let me = v.me.clone();
        crate::spelling::watch(move || me.upgrade().inspect(|v| v.canvas.queue_draw()).is_some());
        v
    }

    // ---------------------------------------------------------------- places

    /// Pixels for a point of the slide.
    fn scale(&self) -> f64 {
        let (w, h) = self.size();
        let (vw, vh) = (f64::from(self.canvas.width().max(200)), f64::from(self.canvas.height().max(150)));
        match self.mode.get() {
            Zoom::Percent(p) => p / 100.0 * strip::PX,
            Zoom::Width => ((vw - 2.0 * PAD) / w).clamp(0.05, 10.0),
            _ => ((vw - 2.0 * PAD) / w).min((vh - 2.0 * PAD) / h).clamp(0.05, 10.0),
        }
    }

    /// The size of the slide in points.
    pub fn size(&self) -> (f64, f64) {
        let e = self.ed.borrow();
        (f64::from(e.deck().w_pt.max(1.0)), f64::from(e.deck().h_pt.max(1.0)))
    }

    /// The slide's box on the widget.
    fn place(&self) -> (f64, f64, f64, f64) {
        let (w, h) = self.size();
        let k = self.scale();
        let (pw, ph) = ((w * k).round(), (h * k).round());
        let (vw, vh) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let (sx, sy) = self.canvas.scroll();
        let x = if pw + 2.0 * PAD > vw { PAD - sx } else { ((vw - pw) / 2.0).round() };
        let y = if ph + 2.0 * PAD > vh { PAD - sy } else { ((vh - ph) / 2.0).round() };
        (x, y, pw, ph)
    }

    fn set_extent(&self) {
        let (w, h) = self.size();
        let k = self.scale();
        let fit = matches!(self.mode.get(), Zoom::Page);
        self.canvas.set_content(if fit { 1.0 } else { w * k + 2.0 * PAD }, if fit { 1.0 } else { h * k + 2.0 * PAD });
    }

    /// A point of the widget as a part of the slide.
    fn on_slide(&self, x: f64, y: f64) -> (f32, f32) {
        let p = self.place();
        (((x - p.0) / p.2) as f32, ((y - p.1) / p.3) as f32)
    }

    // ---------------------------------------------------------------- changes

    /// Runs a step of the editor and shows the result.
    pub fn edit<T>(&self, f: impl FnOnce(&mut DeckEdit) -> T) -> T {
        let (rev, slide, n) = {
            let e = self.ed.borrow();
            (e.revision(), e.slide(), e.deck().slides.len())
        };
        let out = f(&mut self.ed.borrow_mut());
        let (new, at, m) = {
            let e = self.ed.borrow();
            (e.revision(), e.slide(), e.deck().slides.len())
        };
        if new != rev {
            // One slide changed, or the list of slides did.
            let next = self.stamps.borrow().iter().max().copied().unwrap_or(0) + 1;
            let mut s = self.stamps.borrow_mut();
            if n == m && at == slide {
                s[at] = next;
            } else {
                *s = (0..m as u64).map(|i| next + i).collect();
            }
        }
        if at != slide {
            self.show_notes();
        }
        if new != rev { self.changed() } else { self.sync() }
        out
    }

    /// The same for a change that shows on every slide (the theme, the size).
    pub fn edit_all<T>(&self, f: impl FnOnce(&mut DeckEdit) -> T) -> T {
        let out = f(&mut self.ed.borrow_mut());
        self.all_new();
        self.show_notes();
        self.changed();
        out
    }

    fn all_new(&self) {
        let next = self.stamps.borrow().iter().max().copied().unwrap_or(0) + 1;
        let n = self.ed.borrow().deck().slides.len() as u64;
        self.stamps.replace((0..n).map(|i| next + i).collect());
    }

    fn changed(&self) {
        self.last_rev.set(self.last_rev.get() + 1);
        self.set_extent();
        self.sync();
        self.host.changed();
        self.canvas.update_contents(gtk::AccessibleTextContentChange::Insert, 0, 0);
    }

    pub fn sync(&self) {
        self.wake_caret();
        if let Some(t) = &*self.tools.borrow() {
            t.sync(self);
        }
        if let Some(t) = &*self.thumbs.borrow() {
            t.sync(self);
        }
        self.canvas.update_caret_position();
        self.canvas.queue_draw();
        self.host.folio();
    }

    pub fn go_slide(&self, i: usize) {
        let i = i.min(self.ed.borrow().deck().slides.len() - 1);
        if i != self.ed.borrow().slide() {
            self.im.reset();
            self.edit(|e| e.go(i));
            self.canvas.announce(&tf!("Slide {a}: {b}", a = i + 1, b = self.ed.borrow().slide_words(i).first().cloned().unwrap_or_default()), gtk::AccessibleAnnouncementPriority::Medium);
        }
    }

    /// The box with the notes under the slide.
    pub fn notes_show(&self, on: bool) {
        if let Some(w) = self.root.end_child() {
            w.set_visible(on);
        }
        ui::set_on(&self.actions, "notes", on);
    }

    pub fn show_notes(&self) {
        let t = self.ed.borrow().this().notes.clone();
        let b = self.notes.buffer();
        if b.text(&b.start_iter(), &b.end_iter(), false) != t {
            self.notes_quiet.set(true);
            b.set_text(&t);
            self.notes_quiet.set(false);
        }
    }

    pub fn set_tool(&self, t: Option<Tool>) {
        self.canvas.set_cursor_from_name(Some(if t.is_some() { "crosshair" } else { "default" }));
        if t.is_some() {
            self.host.say("Draw it on the slide, or click for the usual size.");
            self.canvas.grab_focus();
        }
        self.tool.replace(t);
    }

    fn wake_caret(&self) {
        self.caret_on.set(true);
        if let Some(id) = self.blink.borrow_mut().take() {
            id.remove();
        }
        let s = self.canvas.settings();
        if !s.is_gtk_cursor_blink() || !self.canvas.has_focus() || self.ed.borrow().text.is_none() {
            return;
        }
        let half = (s.gtk_cursor_blink_time() / 2).clamp(200, 2000) as u64;
        let me = self.me.clone();
        let id = glib::timeout_add_local(std::time::Duration::from_millis(half), move || {
            let Some(v) = me.upgrade() else { return glib::ControlFlow::Break };
            v.caret_on.set(!v.caret_on.get());
            v.canvas.queue_draw();
            glib::ControlFlow::Continue
        });
        self.blink.replace(Some(id));
    }

    // ---------------------------------------------------------------- drawing

    fn draw(&self, snap: &gtk::Snapshot, w: f64, h: f64) {
        let p = self.place();
        let r = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        snap.append_color(&brand::rgba(0x1800_0000), &r(p.0, p.1 + 2.0, p.2, p.3 + 3.0));
        let preview = self.preview.borrow();
        let live = !preview.boxes.is_empty() || preview.turn.is_some() || preview.line.is_some();
        let sf = f64::from(self.canvas.scale_factor());
        if live || p.2 * sf > 4000.0 {
            let cr = snap.append_cairo(&r(0.0, 0.0, w, h));
            cr.rectangle(p.0, p.1, p.2, p.3);
            cr.clip();
            cr.translate(p.0, p.1);
            self.paint_preview(&cr, &preview, p.2, p.3);
        } else {
            let slide = self.ed.borrow().slide();
            let key = (self.stamps.borrow()[slide], slide, (p.2 * sf) as i32, (p.3 * sf) as i32);
            let old = self.picture.borrow().as_ref().filter(|t| t.0 == key).map(|t| t.1.clone());
            let t = old.or_else(|| {
                let s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, key.2.max(1), key.3.max(1)).ok()?;
                {
                    let cr = gtk::cairo::Context::new(&s).ok()?;
                    cr.scale(sf, sf);
                    let e = self.ed.borrow();
                    paint::slide(&cr, e.deck(), e.this(), p.2, p.3);
                }
                let t = strip::texture(s)?;
                self.picture.replace(Some((key, t.clone())));
                Some(t)
            });
            if let Some(t) = t {
                snap.append_texture(&t, &r(p.0, p.1, p.2, p.3));
            }
        }
        let cr = snap.append_cairo(&r(0.0, 0.0, w, h));
        self.paint_marks(&cr, &preview, p);
    }

    fn paint_preview(&self, cr: &gtk::cairo::Context, v: &Preview, w: f64, h: f64) {
        let mut e = self.ed.borrow_mut();
        let mut change: Vec<(usize, i32)> = Vec::new();
        let ids: Vec<i32> = v.boxes.iter().map(|b| b.0).chain(v.turn.map(|t| t.0)).chain(v.line.map(|l| l.0)).collect();
        for id in ids {
            change.extend(e.shapes_of(id).into_iter().map(|k| (k, id)));
        }
        let (deck, s) = (e.deck(), e.this());
        paint::background(cr, s, w, h);
        for (i, sh) in s.shapes.iter().enumerate() {
            let Some((_, id)) = change.iter().find(|c| c.0 == i) else {
                paint::shape(cr, deck, s, sh, w, h);
                continue;
            };
            let mut n: SShape = sh.clone();
            if let Some((_, a, b)) = v.boxes.iter().find(|b| b.0 == *id) {
                // A part of a group keeps its place in the group.
                let k = (b.w / a.w.max(1e-6), b.h / a.h.max(1e-6));
                (n.x, n.y, n.w, n.h) = (b.x + (sh.x - a.x) * k.0, b.y + (sh.y - a.y) * k.1, sh.w * k.0, sh.h * k.1);
            }
            if let Some((_, d)) = v.turn {
                n.rotation = d;
            }
            if let Some((_, a, b)) = v.line {
                let (r, fh, fv) = arrange::line_box(a, b);
                (n.x, n.y, n.w, n.h, n.flip_h, n.flip_v) = (r.x, r.y, r.w, r.h, fh, fv);
            }
            paint::shape(cr, deck, s, &n, w, h);
        }
    }

    /// The lines, handles, caret and selection over the slide.
    fn paint_marks(&self, cr: &gtk::cairo::Context, v: &Preview, p: (f64, f64, f64, f64)) {
        let red = 0xFF00_0000 | brand::now(brand::RED);
        let k = p.2 / self.size().0;
        let focus = self.canvas.has_focus();
        // Boxes that wait for text show where they are.
        {
            let e = self.ed.borrow();
            let text = e.text.as_ref().map(|t| t.shape);
            for (at, sh) in e.this().shapes.iter().enumerate().filter(|(_, s)| places::waits(s)) {
                cr.saved(|cr| {
                    turn(cr, sh, p);
                    cr.set_dash(&[4.0, 4.0], 0.0);
                    let (x, y, w, h) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3, f64::from(sh.w) * p.2, f64::from(sh.h) * p.3);
                    cr.frame_rect(x + 0.5, y + 0.5, w, h, 1.0, 0x9080_7A70);
                    cr.set_dash(&[], 0.0);
                    // The words are on the screen only, never in the file.
                    if text != Some(at) {
                        cr.translate(x, y);
                        places::hint(cr, sh, w, h, k);
                    }
                });
            }
            let slide = e.slide();
            for h in self.hits.borrow().iter().filter(|h| h.0 == slide) {
                self.paint_text_range(cr, e.this().shapes.get(h.1), p, k, (h.2, h.3), (h.2, h.4), 0x70FF_B089);
            }
        }
        let text = self.ed.borrow().text;
        if let Some(t) = text {
            let e = self.ed.borrow();
            let sh = e.this().shapes.get(t.shape);
            let (a, b) = t.range();
            if a != b {
                self.paint_text_range(cr, sh, p, k, a, b, if focus { 0x4CC4_421A } else { 0x2CC4_421A });
            }
            if let Some(sh) = sh.filter(|_| crate::spelling::ready()) {
                self.paint_waves(cr, sh, p, k, (a == b).then_some(b));
            }
            if let Some(sh) = sh {
                cr.saved(|cr| {
                    turn(cr, sh, p);
                    let (x, y) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3);
                    // The frame and its small handles follow the pointer while the box gets another size.
                    let r = v.boxes.first().map_or(Rect::new(sh.x, sh.y, sh.w, sh.h), |b| b.2);
                    let (fx, fy, fw, fh) = (p.0 + f64::from(r.x) * p.2 - 1.0, p.1 + f64::from(r.y) * p.3 - 1.0, f64::from(r.w) * p.2 + 2.0, f64::from(r.h) * p.3 + 2.0);
                    cr.frame_rect(fx, fy, fw, fh, 1.0, red);
                    for (sx, sy) in SIDES.into_iter().filter(|s| has_handle(*s, fw, fh)) {
                        let (hx, hy) = (fx + fw * f64::from(sx + 1) / 2.0, fy + fh * f64::from(sy + 1) / 2.0);
                        cr.fill_rect(hx - 3.5, hy - 3.5, 7.0, 7.0, red);
                        cr.fill_rect(hx - 2.5, hy - 2.5, 5.0, 5.0, 0xFFFF_FFFF);
                    }
                    if a == b && focus && v.boxes.is_empty() {
                        let l = slide_text::text_lines(sh, f64::from(sh.w) * p.2 / k, f64::from(sh.h) * p.3 / k);
                        turn_text(cr, sh, p, k);
                        if let (Some(line), Some(ln)) = (l.get(b.0), sh.lines.get(b.0)) {
                            let (cx, cy, ch) = line.caret(b.1);
                            let (cx, cy, ch) = (x + cx * k, y + cy * k, ch * k);
                            let pre = self.preedit.borrow();
                            let mut at = cx;
                            if !pre.is_empty() {
                                let d = voffice_draw::fonts::desc(ln.font.as_deref(), f64::from(ln.size_pt) * k, ln.bold, ln.italic);
                                let l = voffice_draw::fonts::layout(&pre, &d);
                                let (tw, th) = voffice_draw::fonts::size(&l);
                                cr.fill_rect(cx, cy, tw + 2.0, th, 0xFFFF_FFFF);
                                cr.color(0xFF00_0000);
                                cr.text(cx, cy, &l);
                                cr.fill_rect(cx, cy + th, tw, 1.0, 0xFF00_0000);
                                at += tw;
                            }
                            if self.caret_on.get() {
                                cr.fill_rect(at - 0.75, cy, 2.0, ch, red);
                            }
                            self.im.set_cursor_location(&gdk::Rectangle::new(at as i32, cy as i32, 1, ch as i32));
                        }
                    }
                });
            }
        } else {
            let sel = self.frame_now();
            if let Some(f) = &sel {
                // Each of several objects has a thin line of its own.
                if f.many {
                    for o in self.ed.borrow_mut().chosen() {
                        let b = v.boxes.iter().find(|b| b.0 == o.id).map_or(rect_of(&o), |b| b.2);
                        cr.saved(|cr| {
                            turn_rect(cr, b, o.rotation, p);
                            cr.frame_rect(p.0 + f64::from(b.x) * p.2, p.1 + f64::from(b.y) * p.3, f64::from(b.w) * p.2, f64::from(b.h) * p.3, 1.0, red);
                        });
                    }
                }
                self.paint_handles(cr, f, v, p, red);
            }
        }
        for g in &v.guides {
            let at = f64::from(g.pos);
            cr.set_dash(&[4.0, 3.0], 0.0);
            if g.vertical {
                cr.segment(p.0 + at * p.2, p.1, p.0 + at * p.2, p.1 + p.3, 1.0, 0xFF2B_5BA6);
            } else {
                cr.segment(p.0, p.1 + at * p.3, p.0 + p.2, p.1 + at * p.3, 1.0, 0xFF2B_5BA6);
            }
            cr.set_dash(&[], 0.0);
        }
        if let Some(f) = v.frame {
            let b = (p.0 + f64::from(f.x) * p.2, p.1 + f64::from(f.y) * p.3, f64::from(f.w) * p.2, f64::from(f.h) * p.3);
            cr.fill_rect(b.0, b.1, b.2, b.3, 0x20C4_421A);
            cr.frame_rect(b.0 + 0.5, b.1 + 0.5, b.2, b.3, 1.0, red);
        }
        if let Drag::Draw { tool: Tool::Line(..), .. } = &*self.drag.borrow() {
            if let Some((_, a, b)) = v.line {
                cr.segment(p.0 + f64::from(a.x) * p.2, p.1 + f64::from(a.y) * p.3, p.0 + f64::from(b.x) * p.2, p.1 + f64::from(b.y) * p.3, 2.0, red);
            }
        }
    }

    fn paint_text_range(&self, cr: &gtk::cairo::Context, sh: Option<&SShape>, p: (f64, f64, f64, f64), k: f64, a: (usize, usize), b: (usize, usize), ink: u32) {
        let Some(sh) = sh else { return };
        cr.saved(|cr| {
            turn(cr, sh, p);
            let (x, y) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3);
            let l = slide_text::text_lines(sh, f64::from(sh.w) * p.2 / k, f64::from(sh.h) * p.3 / k);
            turn_text(cr, sh, p, k);
            for i in a.0..=b.0 {
                let (Some(line), Some(ln)) = (l.get(i), sh.lines.get(i)) else { continue };
                let (from, to) = (if i == a.0 { a.1 } else { 0 }, if i == b.0 { b.1 } else { ln.words().len() });
                for q in line.boxes(from, to) {
                    cr.fill_rect(x + q.0 * k, y + q.1 * k, (q.2 * k).max(2.0), q.3 * k, ink);
                }
                if i < b.0 && from >= to {
                    let c = line.caret(from);
                    cr.fill_rect(x + c.0 * k, y + c.1 * k, 5.0, c.2 * k, ink);
                }
            }
        });
    }

    /// The wavy lines under the wrong words of the text that a person edits. The word with the caret waits until it is done.
    fn paint_waves(&self, cr: &gtk::cairo::Context, sh: &SShape, p: (f64, f64, f64, f64), k: f64, caret: Option<(usize, usize)>) {
        cr.saved(|cr| {
            turn(cr, sh, p);
            let (x, y) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3);
            let l = slide_text::text_lines(sh, f64::from(sh.w) * p.2 / k, f64::from(sh.h) * p.3 / k);
            turn_text(cr, sh, p, k);
            for (i, (line, ln)) in l.iter().zip(&sh.lines).enumerate() {
                for w in crate::spelling::faults(ln.words()).iter() {
                    if caret.is_some_and(|c| c.0 == i && c.1 == w.end) {
                        continue;
                    }
                    for q in line.boxes(w.start, w.end) {
                        let step = (q.3 * k * 0.07).clamp(1.2, 4.0);
                        ui::wave_on(cr, x + q.0 * k, y + (q.1 + q.3 * 0.84) * k, q.2 * k, step);
                    }
                }
            }
        });
    }

    /// The wrong word at the caret: its paragraph, its place there, and the word.
    fn wrong_word(&self) -> Option<(usize, std::ops::Range<usize>, String)> {
        let e = self.ed.borrow();
        let (a, b) = e.text?.range();
        let words = e.lines().get(b.0)?.words().to_string();
        let r = crate::spelling::faults(&words).iter().find(|r| a == b && r.start <= b.1 && b.1 <= r.end)?.clone();
        let word = words[r.clone()].to_string();
        Some((b.0, r, word))
    }

    fn paint_handles(&self, cr: &gtk::cairo::Context, f: &Frame, v: &Preview, p: (f64, f64, f64, f64), red: u32) {
        let dot = |x: f64, y: f64, round: bool| {
            if round {
                cr.new_path();
                cr.arc(x, y, 5.5, 0.0, std::f64::consts::TAU);
                cr.color(red);
                let _ = cr.fill();
                cr.arc(x, y, 3.5, 0.0, std::f64::consts::TAU);
                cr.color(0xFFFF_FFFF);
                let _ = cr.fill();
            } else {
                cr.fill_rect(x - 5.0, y - 5.0, 10.0, 10.0, red);
                cr.fill_rect(x - 3.5, y - 3.5, 7.0, 7.0, 0xFFFF_FFFF);
            }
        };
        if let Some((a, b)) = f.line {
            let (a, b) = v.line.map_or((a, b), |l| (l.1, l.2));
            for q in [a, b] {
                dot(p.0 + f64::from(q.x) * p.2, p.1 + f64::from(q.y) * p.3, true);
            }
            return;
        }
        let b = if v.boxes.is_empty() { f.rect } else { arrange::bounds(&v.boxes.iter().map(|b| b.2).collect::<Vec<_>>()) };
        let t = v.turn.map_or(f.turn, |t| t.1);
        cr.saved(|cr| {
            turn_rect(cr, b, t, p);
            let (x, y, w, h) = (p.0 + f64::from(b.x) * p.2, p.1 + f64::from(b.y) * p.3, f64::from(b.w) * p.2, f64::from(b.h) * p.3);
            cr.frame_rect(x, y, w, h, 1.5, red);
            for (sx, sy) in SIDES {
                if !has_handle((sx, sy), w, h) {
                    continue;
                }
                dot(x + w * f64::from(sx + 1) / 2.0, y + h * f64::from(sy + 1) / 2.0, false);
            }
            if !f.many {
                cr.segment(x + w / 2.0, y - 5.0, x + w / 2.0, y - 20.0, 1.0, red);
                dot(x + w / 2.0, y - 24.0, true);
            }
        });
    }

    /// The frame around the selection.
    fn frame_now(&self) -> Option<Frame> {
        let mut e = self.ed.borrow_mut();
        let l = e.chosen();
        let first = l.first()?;
        if l.len() > 1 {
            return Some(Frame { rect: arrange::bounds(&l.iter().map(rect_of).collect::<Vec<_>>()), turn: 0.0, many: true, line: None });
        }
        let geom = e.shapes_of(first.id).first().and_then(|k| e.this().shapes.get(*k)).map(|s| s.geom.clone()).unwrap_or_default();
        let r = rect_of(first);
        let line = (is_line(first, &geom) && first.rotation == 0.0).then(|| arrange::line_ends(r, first.flip_h, first.flip_v));
        Some(Frame { rect: r, turn: first.rotation, many: false, line })
    }

    // ---------------------------------------------------------------- mouse

    /// The handle under a point of the widget.
    fn handle_at(&self, x: f64, y: f64) -> Option<Handle> {
        // While text is open the handles are smaller, so that they leave the first letters alone.
        let text = self.ed.borrow().text.is_some();
        let far = if text { 5.0 } else { 9.0 };
        let f = self.frame_now()?;
        let p = self.place();
        let near = |a: f64, b: f64| (x - a).abs() < far && (y - b).abs() < far;
        if let Some((a, b)) = f.line {
            let at = |q: Point| (p.0 + f64::from(q.x) * p.2, p.1 + f64::from(q.y) * p.3);
            let (a, b) = (at(a), at(b));
            return if near(b.0, b.1) { Some(Handle::End(false)) } else if near(a.0, a.1) { Some(Handle::End(true)) } else { None };
        }
        let b = f.rect;
        let (bx, by, w, h) = (p.0 + f64::from(b.x) * p.2, p.1 + f64::from(b.y) * p.3, f64::from(b.w) * p.2, f64::from(b.h) * p.3);
        // Turn the point back instead of the frame.
        let a = -f64::from(f.turn).to_radians();
        let (cx, cy) = (bx + w / 2.0, by + h / 2.0);
        let (qx, qy) = (cx + (x - cx) * a.cos() - (y - cy) * a.sin(), cy + (x - cx) * a.sin() + (y - cy) * a.cos());
        let near = |a: f64, b: f64| (qx - a).abs() < far && (qy - b).abs() < far;
        if !f.many && !text && near(cx, by - 24.0) {
            return Some(Handle::Turn);
        }
        SIDES.into_iter().rev().filter(|s| has_handle(*s, w, h)).find(|(sx, sy)| near(bx + w * f64::from(sx + 1) / 2.0, by + h * f64::from(sy + 1) / 2.0)).map(Handle::Side)
    }

    /// The place in the text of a shape under a point of the widget, and whether the point is in the shape's box.
    fn text_at(&self, shape: usize, x: f64, y: f64) -> Option<((usize, usize), bool)> {
        let e = self.ed.borrow();
        let sh = e.this().shapes.get(shape)?;
        let k = self.place().2 / f64::from(e.deck().w_pt);
        let (qx, qy, w, h) = self.in_shape(sh, x, y);
        let l = slide_text::text_lines(sh, w / k, h / k);
        let bottom = l.last().map_or(0.0, |l| (l.y + l.h) * k);
        let (tx, ty) = slide_text::to_text(sh, w / k, h / k, qx / k, qy / k);
        Some((slide_text::text_at(&l, tx, ty), qx >= -4.0 && qx <= w + 4.0 && qy >= -4.0 && qy <= h.max(bottom) + 4.0))
    }

    fn press(self: &Rc<Self>, n: i32, x: f64, y: f64, m: gdk::ModifierType) {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        self.canvas.grab_focus();
        self.im.reset();
        self.goal.set(None);
        let at = self.on_slide(x, y);
        let tool = self.tool.borrow().clone();
        if let Some(tool) = tool {
            self.drag.replace(Drag::Draw { tool, from: at });
            return;
        }
        // In the text that is open. Its frame moves the box, as in other programs for slides.
        let open = self.ed.borrow().text;
        let handle = self.handle_at(x, y);
        if let Some(t) = open.filter(|_| handle.is_none()) {
            if self.on_frame(t.shape, x, y) {
                let o = self.ed.borrow_mut().object(t.id);
                self.edit(|e| e.select(Some(t.id), false));
                self.drag.replace(Drag::Move { boxes: o.iter().map(|o| (o.id, rect_of(o))).collect(), from: at, moved: false });
                self.again.set(None);
                return;
            }
            if let Some((q, true)) = self.text_at(t.shape, x, y) {
                self.select_in_text(q, n, shift);
                self.drag.replace(Drag::Text);
                return;
            }
        }
        if let Some(h) = handle {
            let Some(f) = self.frame_now() else { return };
            let (boxes, id, keep) = {
                let mut e = self.ed.borrow_mut();
                let l = e.chosen();
                (l.iter().map(|o| (o.id, rect_of(o))).collect::<Vec<_>>(), l[0].id, l.len() > 1 || matches!(l[0].kind.as_str(), "picture" | "image" | "media" | "group"))
            };
            self.drag.replace(match h {
                Handle::Side(side) => Drag::Size { boxes, frame: f.rect, turn: f.turn, side, from: at, keep: keep && side.0 != 0 && side.1 != 0 },
                Handle::Turn => Drag::Turn { id, frame: f.rect },
                Handle::End(first) => {
                    let (a, b) = f.line.unwrap_or_default();
                    Drag::End { id, stay: if first { b } else { a }, first }
                }
            });
            return;
        }
        let near = (4.0 / self.place().2) as f32;
        let hit = self.ed.borrow_mut().hit(at.0, at.1, near);
        let Some(id) = hit else {
            self.edit(|e| e.select(None, shift || ctrl));
            self.drag.replace(Drag::Frame { from: at });
            return;
        };
        let was = self.ed.borrow().selected == [id];
        if n >= 2 {
            self.open(id, Some((x, y)));
            return;
        }
        if shift || ctrl {
            self.edit(|e| e.select(Some(id), true));
        } else if !self.ed.borrow().selected.contains(&id) || open.is_some() {
            self.edit(|e| e.select(Some(id), false));
        }
        let boxes = self.ed.borrow_mut().chosen().iter().map(|o| (o.id, rect_of(o))).collect();
        self.drag.replace(Drag::Move { boxes, from: at, moved: false });
        // A click on words or on an empty place opens it, as soon as the button is up and nothing moved. In a drawn shape,
        // outside its words, that is the second click.
        self.goal.set(None);
        self.again.set(((was || self.on_words(id, x, y)) && !shift && !ctrl).then_some((id, x, y)));
    }

    /// Whether a point is on the thin frame around a shape.
    fn on_frame(&self, shape: usize, x: f64, y: f64) -> bool {
        let e = self.ed.borrow();
        let Some(sh) = e.this().shapes.get(shape) else { return false };
        let (qx, qy, w, h) = self.in_shape(sh, x, y);
        let near = |a: f64| (-5.0..=1.5).contains(&a);
        let (dx, dy) = ((-qx).max(qx - w), (-qy).max(qy - h));
        near(-dx.max(dy))
    }

    /// A point of the widget, measured from the corner of a shape as if the shape was not turned, and the size of the shape.
    fn in_shape(&self, sh: &SShape, x: f64, y: f64) -> (f64, f64, f64, f64) {
        let p = self.place();
        let (bx, by, w, h) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3, f64::from(sh.w) * p.2, f64::from(sh.h) * p.3);
        let a = -f64::from(sh.rotation).to_radians();
        let (cx, cy) = (bx + w / 2.0, by + h / 2.0);
        (cx + (x - cx) * a.cos() - (y - cy) * a.sin() - bx, cy + (x - cx) * a.sin() + (y - cy) * a.cos() - by, w, h)
    }

    /// Whether one click opens an object at this point: on its words, in a text box, or in an empty place.
    fn on_words(&self, id: i32, x: f64, y: f64) -> bool {
        let shapes = {
            let mut e = self.ed.borrow_mut();
            if e.object(id).is_none_or(|o| matches!(o.kind.as_str(), "group" | "table" | "chart")) {
                return false;
            }
            e.shapes_of(id)
        };
        let e = self.ed.borrow();
        let k = self.place().2 / self.size().0;
        shapes.iter().filter_map(|i| e.this().shapes.get(*i)).any(|sh| {
            let (qx, qy, w, h) = self.in_shape(sh, x, y);
            if places::waits(sh) {
                return places::thing(sh).is_none() || places::on_button(w, h, qx, qy);
            }
            let l = slide_text::text_lines(sh, w / k, h / k);
            let (tx, ty) = slide_text::to_text(sh, w / k, h / k, qx / k, qy / k);
            l.iter().zip(&sh.lines).any(|(t, l)| ty >= t.y - 2.0 && ty <= t.y + t.h + 2.0 && t.boxes(0, l.words().len()).iter().any(|b| tx >= b.0 - 6.0 && tx <= b.0 + b.2 + 6.0))
        })
    }

    /// The pointer over the words of an object, or over the button of an empty place.
    fn words_cursor(&self, id: i32) -> &'static str {
        let mut e = self.ed.borrow_mut();
        let shapes = e.shapes_of(id);
        if shapes.iter().any(|i| places::thing(&e.this().shapes[*i]).is_some()) { "pointer" } else { "text" }
    }

    fn select_in_text(&self, q: (usize, usize), n: i32, shift: bool) {
        let mut e = self.ed.borrow_mut();
        let words = e.lines().get(q.0).map(|l| l.words().to_string()).unwrap_or_default();
        let (a, b) = match n {
            1 => (q, q),
            2 => {
                let (a, b) = documents_core::edit::text::word_at(&words, q.1);
                ((q.0, a), (q.0, b))
            }
            _ => ((q.0, 0), (q.0, words.len())),
        };
        let a = if shift && n == 1 { e.text.map_or(a, |t| t.anchor) } else { a };
        e.set_caret(a, b);
        drop(e);
        self.sync();
    }

    /// Opens an object: its text, or the page with its cells or numbers.
    pub fn open(self: &Rc<Self>, id: i32, at: Option<(f64, f64)>) {
        let (kind, thing) = {
            let mut e = self.ed.borrow_mut();
            let shapes = e.shapes_of(id);
            (e.object(id).map(|o| o.kind).unwrap_or_default(), shapes.iter().find_map(|i| places::thing(&e.this().shapes[*i])))
        };
        if let Some(thing) = thing {
            match thing {
                places::Thing::Picture => dialogs::picture(self, false),
                places::Thing::Chart => dialogs::new_chart(self, 0),
                places::Thing::Table => {
                    let me = self.me.clone();
                    let pop = ui::table_pop(move |r, c| {
                        if let Some(v) = me.upgrade() {
                            v.edit(|e| e.add_table(r, c));
                            v.canvas.grab_focus();
                        }
                    });
                    let (x, y) = at.unwrap_or_else(|| self.menu_place());
                    ui::pop_at(&self.canvas, x, y, &pop);
                }
            }
            return;
        }
        match kind.as_str() {
            "table" => dialogs::table(self, id),
            "chart" => dialogs::chart(self, Some(id)),
            _ => {
                if self.edit(|e| e.start_text(id)) {
                    let shape = self.ed.borrow().text.map_or(0, |t| t.shape);
                    if let Some((q, _)) = at.and_then(|(x, y)| self.text_at(shape, x, y)) {
                        self.edit(|e| e.set_caret(q, q));
                    }
                }
            }
        }
    }

    fn drag_to(&self, x: f64, y: f64, m: gdk::ModifierType) {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        let alt = m.contains(gdk::ModifierType::ALT_MASK);
        let at = self.on_slide(x, y);
        let p = self.place();
        let (w, h) = self.size();
        let (w, h) = (w as f32, h as f32);
        let near = if alt { 0.0 } else { (6.0 / p.2) as f32 };
        let mut v = Preview::default();
        let drag = self.drag.borrow().clone();
        match drag {
            Drag::None => return,
            Drag::Text => {
                let Some(t) = self.ed.borrow().text else { return };
                if let Some((q, _)) = self.text_at(t.shape, x, y) {
                    self.ed.borrow_mut().set_caret(t.anchor, q);
                    self.sync();
                }
                return;
            }
            Drag::Move { boxes, from, .. } => {
                let mut d = (at.0 - from.0, at.1 - from.1);
                if shift {
                    // Only across or only down.
                    if d.0.abs() * w > d.1.abs() * h { d.1 = 0.0 } else { d.0 = 0.0 }
                }
                let b = arrange::bounds(&boxes.iter().map(|b| b.1).collect::<Vec<_>>());
                let s = arrange::snap(Rect::new(b.x + d.0, b.y + d.1, b.w, b.h), &self.others(&boxes), None, near);
                d = (s.rect.x - b.x, s.rect.y - b.y);
                v.boxes = boxes.iter().map(|(id, r)| (*id, *r, Rect::new(r.x + d.0, r.y + d.1, r.w, r.h))).collect();
                v.guides = s.guides;
                self.drag.replace(Drag::Move { boxes, from, moved: true });
            }
            Drag::Size { boxes, frame, turn, side, from, keep } => {
                // Points are the same across and down; parts of the slide are not.
                let f = Rect::new(frame.x * w, frame.y * h, frame.w * w, frame.h * h);
                let keep = keep != shift;
                let n = arrange::pull(f, turn, side, ((at.0 - from.0) * w, (at.1 - from.1) * h), keep, ctrl);
                let mut n = Rect::new(n.x / w, n.y / h, n.w / w, n.h / h);
                if turn == 0.0 && !keep && !ctrl {
                    let s = arrange::snap_resize(n, &self.others(&boxes), None, near, (side.0 >= 0, side.1 >= 0));
                    if side.0 != 0 {
                        (n.x, n.w) = (s.rect.x, s.rect.w);
                    }
                    if side.1 != 0 {
                        (n.y, n.h) = (s.rect.y, s.rect.h);
                    }
                    v.guides = s.guides.into_iter().filter(|g| if g.vertical { side.0 != 0 } else { side.1 != 0 }).collect();
                }
                let k = (n.w / frame.w.max(1e-6), n.h / frame.h.max(1e-6));
                v.boxes = boxes.iter().map(|(id, r)| (*id, *r, Rect::new(n.x + (r.x - frame.x) * k.0, n.y + (r.y - frame.y) * k.1, r.w * k.0, r.h * k.1))).collect();
            }
            Drag::Turn { id, frame } => {
                let f = Rect::new(frame.x * w, frame.y * h, frame.w * w, frame.h * h);
                let d = arrange::turn_to(f, Point::new(at.0 * w, at.1 * h), shift);
                v.turn = Some((id, d));
                self.host.say(&format!("{}°", d.round()));
            }
            Drag::End { id, stay, first } => {
                let mut q = Point::new(at.0, at.1);
                if shift {
                    q = straight(stay, q, w, h);
                }
                v.line = Some(if first { (id, q, stay) } else { (id, stay, q) });
            }
            Drag::Frame { from } => v.frame = Some(Rect::new(from.0.min(at.0), from.1.min(at.1), (from.0 - at.0).abs(), (from.1 - at.1).abs())),
            Drag::Draw { tool, from } => match tool {
                Tool::Line(..) => {
                    let mut q = Point::new(at.0, at.1);
                    if shift {
                        q = straight(Point::new(from.0, from.1), q, w, h);
                    }
                    v.line = Some((i32::MIN, Point::new(from.0, from.1), q));
                }
                _ => {
                    let mut d = (at.0 - from.0, at.1 - from.1);
                    if shift {
                        // As wide as it is high.
                        let s = (d.0.abs() * w).max(d.1.abs() * h);
                        d = (s / w * d.0.signum(), s / h * d.1.signum());
                    }
                    v.frame = Some(Rect::new(from.0.min(from.0 + d.0), from.1.min(from.1 + d.1), d.0.abs(), d.1.abs()));
                }
            },
        }
        self.preview.replace(v);
        self.canvas.queue_draw();
    }

    /// The boxes of the objects that do not move, to line up with.
    fn others(&self, moving: &[(i32, Rect)]) -> Vec<Rect> {
        self.ed.borrow_mut().objects().iter().filter(|o| !moving.iter().any(|m| m.0 == o.id) && o.rotation == 0.0).map(rect_of).collect()
    }

    fn drag_end(self: &Rc<Self>) {
        let d = self.drag.replace(Drag::None);
        let v = self.preview.take();
        let again = self.again.take();
        match d {
            Drag::Move { moved, .. } if moved && !v.boxes.is_empty() => {
                let l: Vec<(i32, Rect)> = v.boxes.iter().map(|b| (b.0, b.2)).collect();
                if v.boxes.iter().any(|b| b.1 != b.2) {
                    self.edit(|e| e.put(0, &l));
                }
            }
            Drag::Move { .. } => {
                if let Some((id, x, y)) = again {
                    let has = {
                        let mut e = self.ed.borrow_mut();
                        let l = e.shapes_of(id);
                        l.iter().any(|k| places::waits(&e.this().shapes[*k]) || e.this().shapes[*k].lines.iter().any(|l| !l.words().is_empty()))
                    };
                    if has {
                        self.open(id, Some((x, y)));
                    }
                }
            }
            Drag::Size { .. } if !v.boxes.is_empty() => {
                let l: Vec<(i32, Rect)> = v.boxes.iter().map(|b| (b.0, b.2)).collect();
                self.edit(|e| e.put(0, &l));
            }
            Drag::Turn { id, .. } => {
                if let Some((_, d)) = v.turn {
                    self.edit(|e| e.each(0, |e, i, _| e.set_rotation(i, id, d)));
                }
            }
            Drag::End { id, .. } => {
                if let Some((_, a, b)) = v.line {
                    let (r, fh, fv) = arrange::line_box(a, b);
                    let old = self.ed.borrow_mut().object(id).map_or((false, false), |o| (o.flip_h, o.flip_v));
                    self.edit(|e| {
                        e.each(0, |e, i, _| {
                            e.update_object(i, id, r.x, r.y, r.w, r.h, None);
                            if old.0 != fh {
                                e.flip_object(i, id, true);
                            }
                            if old.1 != fv {
                                e.flip_object(i, id, false);
                            }
                        })
                    });
                }
            }
            Drag::Frame { .. } => {
                if let Some(f) = v.frame.filter(|f| f.w > 0.003 || f.h > 0.003) {
                    self.edit(|e| {
                        let l = e.inside(f);
                        l.into_iter().for_each(|id| {
                            if !e.selected.contains(&id) {
                                e.select(Some(id), true);
                            }
                        });
                    });
                }
            }
            Drag::Draw { tool, from } => {
                let ink = self.accent();
                self.set_tool(None);
                match tool {
                    Tool::Line(kind, arrow) => {
                        let ends = v.line.map(|l| (l.1, l.2)).filter(|(a, b)| (a.x - b.x).abs() + (a.y - b.y).abs() > 0.01);
                        let (a, b) = ends.unwrap_or((Point::new(from.0, from.1), Point::new((from.0 + 0.25).min(1.0), from.1)));
                        self.edit(|e| e.add_line(&kind, ink, i32::from(arrow), Some((a, b))));
                    }
                    tool => {
                        let (w, h) = self.size();
                        let r = v.frame.filter(|f| f.w > 0.01 && f.h > 0.01).unwrap_or_else(|| {
                            let (bw, bh) = if tool == Tool::TextBox { (0.3, (40.0 / h) as f32) } else { ((h * 0.28 / w) as f32, 0.28) };
                            Rect::new(from.0.clamp(0.0, 1.0 - bw), from.1.clamp(0.0, 1.0 - bh), bw, bh)
                        });
                        match tool {
                            Tool::TextBox => self.edit(|e| e.add_text_box(Some(r))),
                            Tool::Shape(k) => self.edit(|e| e.add_shape(&k, ink, Some(r))),
                            Tool::Line(..) => None,
                        };
                    }
                }
            }
            _ => {}
        }
        self.canvas.queue_draw();
    }

    /// The first accent colour of the theme.
    pub fn accent(&self) -> u32 {
        self.ed.borrow_mut().file().editor().theme().map_or(0xFFC4_421A, |t| 0xFF00_0000 | t.colors.accent[0])
    }

    // ---------------------------------------------------------------- keyboard

    fn type_text(&self, s: &str) {
        self.preedit.borrow_mut().clear();
        let one = {
            let e = self.ed.borrow();
            if e.text.is_none() { if let [id] = e.selected[..] { Some(id) } else { None } } else { None }
        };
        if let Some(id) = one {
            // A place for a picture takes no words.
            let thing = {
                let mut e = self.ed.borrow_mut();
                let shapes = e.shapes_of(id);
                shapes.iter().any(|i| places::thing(&e.this().shapes[*i]).is_some())
            };
            if thing || !self.edit(|e| e.start_text(id)) {
                return;
            }
        }
        if self.ed.borrow().text.is_some() {
            self.goal.set(None);
            self.edit(|e| e.insert(s, TYPING));
        }
    }

    /// Where a menu opens that a key asks for: under the caret, or in the middle of the slide.
    fn menu_place(&self) -> (f64, f64) {
        let p = self.place();
        let at = || {
            let e = self.ed.borrow();
            let t = e.text?;
            let sh = e.this().shapes.get(t.shape)?;
            let k = p.2 / self.size().0;
            let l = slide_text::text_lines(sh, f64::from(sh.w) * p.2 / k, f64::from(sh.h) * p.3 / k);
            let (x, y, h) = l.get(t.head.0)?.caret(t.head.1);
            Some((p.0 + f64::from(sh.x) * p.2 + x * k, p.1 + f64::from(sh.y) * p.3 + (y + h) * k))
        };
        at().unwrap_or((p.0 + p.2 / 2.0, p.1 + p.3 / 2.0))
    }

    /// Up and Down in the text: the place in the next line that is nearest to the same x.
    fn vertical(&self, down: bool) -> Option<(usize, usize)> {
        let e = self.ed.borrow();
        let t = e.text?;
        let sh = e.this().shapes.get(t.shape)?;
        let (w, h) = (f64::from(sh.w * e.deck().w_pt), f64::from(sh.h * e.deck().h_pt));
        let l = slide_text::text_lines(sh, w, h);
        let (x, y, ch) = l.get(t.head.0)?.caret(t.head.1);
        let x = self.goal.get().unwrap_or(x);
        self.goal.set(Some(x));
        let to = if down { y + ch + 2.0 } else { y - 2.0 };
        let (top, end) = (l.first()?.y, l.last().map(|l| l.y + l.h)?);
        if to < top {
            return Some((0, 0));
        }
        if to > end {
            return Some((l.len() - 1, usize::MAX));
        }
        // The gap between two paragraphs belongs to neither.
        let to = if l.iter().any(|q| to >= q.y && to < q.y + q.h) { to } else if down { l.iter().find(|q| q.y > to).map_or(to, |q| q.y + 1.0) } else { l.iter().rev().find(|q| q.y + q.h <= to).map_or(to, |q| q.y + q.h - 1.0) };
        Some(slide_text::text_at(&l, x, to))
    }

    /// The start and end of the line of text with the caret.
    fn line_ends(&self) -> Option<((usize, usize), (usize, usize))> {
        let e = self.ed.borrow();
        let t = e.text?;
        let sh = e.this().shapes.get(t.shape)?;
        let l = slide_text::text_lines(sh, f64::from(sh.w * e.deck().w_pt), f64::from(sh.h * e.deck().h_pt));
        let words = sh.lines.get(t.head.0)?.words();
        let (a, b, end) = l.get(t.head.0)?.row(t.head.1)?;
        // A line that wraps ends before its space, or the caret would show on the next line.
        let last = end || words.as_bytes().get(b) == Some(&b'\n');
        let b = if last { b } else { words.get(a..b).map_or(b, |t| a + t.trim_end().len()) };
        Some(((t.head.0, a), (t.head.0, b)))
    }

    fn key(self: &Rc<Self>, key: gdk::Key, m: gdk::ModifierType) -> bool {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        if m.contains(gdk::ModifierType::ALT_MASK) {
            return false;
        }
        use gdk::Key as K;
        let text = self.ed.borrow().text;
        if let Some(t) = text {
            let go = |to: Option<(usize, usize)>, vertical: bool| {
                if let Some(to) = to {
                    if !vertical {
                        self.goal.set(None);
                    }
                    self.edit(|e| e.set_caret(if shift { t.anchor } else { to }, to));
                }
                true
            };
            let (a, b) = t.range();
            return match key {
                K::Left | K::KP_Left => go(Some(if !shift && a != b && !ctrl { a } else { self.ed.borrow().beside(t.head, false, ctrl) }), false),
                K::Right | K::KP_Right => go(Some(if !shift && a != b && !ctrl { b } else { self.ed.borrow().beside(t.head, true, ctrl) }), false),
                K::Up | K::KP_Up => go(self.vertical(false), true),
                K::Down | K::KP_Down => go(self.vertical(true), true),
                K::Home | K::KP_Home => go(if ctrl { Some((0, 0)) } else { self.line_ends().map(|l| l.0) }, false),
                K::End | K::KP_End => go(if ctrl { Some((usize::MAX, usize::MAX)) } else { self.line_ends().map(|l| l.1) }, false),
                K::Return | K::KP_Enter | K::ISO_Enter => {
                    self.goal.set(None);
                    self.edit(|e| if shift { e.insert("\u{b}", 0) } else { e.enter() });
                    true
                }
                K::BackSpace => {
                    self.edit(|e| e.erase(false, ctrl));
                    true
                }
                K::Delete | K::KP_Delete if !shift => {
                    self.edit(|e| e.erase(true, ctrl));
                    true
                }
                K::Tab | K::KP_Tab | K::ISO_Left_Tab if !ctrl => {
                    let back = shift || key == K::ISO_Left_Tab;
                    let (list, level) = {
                        let e = self.ed.borrow();
                        e.lines().get(t.head.0).map_or((0, 0), |l| (l.list, l.level))
                    };
                    if list > 0 {
                        commands::level(self, if back { -1 } else { 1 });
                    } else if !back {
                        self.edit(|e| e.insert("\t", TYPING));
                    } else if level > 0 {
                        commands::level(self, -1);
                    }
                    true
                }
                K::Escape => {
                    self.im.reset();
                    self.edit(DeckEdit::stop_text);
                    true
                }
                K::Menu => {
                    let p = self.menu_place();
                    self.menu(p.0, p.1);
                    true
                }
                _ => false,
            };
        }
        let some = !self.ed.borrow().selected.is_empty();
        let slide = self.ed.borrow().slide();
        match key {
            K::Left | K::KP_Left if some => self.edit(|e| e.nudge(-1, 0, !shift)),
            K::Right | K::KP_Right if some => self.edit(|e| e.nudge(1, 0, !shift)),
            K::Up | K::KP_Up if some => self.edit(|e| e.nudge(0, -1, !shift)),
            K::Down | K::KP_Down if some => self.edit(|e| e.nudge(0, 1, !shift)),
            K::Up | K::KP_Up | K::Left | K::KP_Left | K::Page_Up | K::KP_Page_Up => self.go_slide(slide.saturating_sub(1)),
            K::Down | K::KP_Down | K::Right | K::KP_Right | K::Page_Down | K::KP_Page_Down => self.go_slide(slide + 1),
            K::Home | K::KP_Home => self.go_slide(0),
            K::End | K::KP_End => self.go_slide(usize::MAX),
            K::Delete | K::KP_Delete | K::BackSpace if some && !shift => self.edit(DeckEdit::delete_objects),
            K::Tab | K::KP_Tab | K::ISO_Left_Tab if !ctrl => {
                // Tab goes over the objects, and out of the slide after the last one.
                let back = shift || key == K::ISO_Left_Tab;
                let next = {
                    let mut e = self.ed.borrow_mut();
                    let now = e.selected.last().copied();
                    let l: Vec<i32> = e.objects().iter().map(|o| o.id).collect();
                    let k = now.and_then(|n| l.iter().position(|i| *i == n));
                    match (k, back) {
                        (None, false) => l.first().copied(),
                        (None, true) => l.last().copied(),
                        (Some(k), false) => l.get(k + 1).copied(),
                        (Some(k), true) => k.checked_sub(1).and_then(|k| l.get(k).copied()),
                    }
                };
                if next.is_none() {
                    self.edit(|e| e.select(None, false));
                    return false;
                }
                self.edit(|e| e.select(next, false));
                self.say_object();
            }
            K::Return | K::KP_Enter | K::F2 if some => {
                let id = self.ed.borrow().selected[0];
                self.open(id, None);
            }
            K::Escape => {
                if self.tool.borrow().is_some() {
                    self.set_tool(None);
                } else if some {
                    self.edit(|e| e.select(None, false));
                } else {
                    return false;
                }
            }
            K::Menu => {
                let p = self.menu_place();
                self.menu(p.0, p.1);
            }
            _ => return false,
        }
        true
    }

    fn say_object(&self) {
        let mut e = self.ed.borrow_mut();
        let Some(o) = e.chosen().first().cloned() else { return };
        let words = e.shapes_of(o.id).into_iter().map(|k| documents_core::edit::deck::shape_words(&e.this().shapes[k])).collect::<Vec<_>>().join(" ");
        let t = format!("{}. {}", o.alt_text.as_deref().filter(|t| !t.is_empty()).unwrap_or(&o.label), words);
        self.canvas.announce(&t, gtk::AccessibleAnnouncementPriority::Medium);
    }

    fn connect(self: &Rc<DeckView>) {
        let c = &self.canvas;
        let me = self.me.clone();
        c.on_draw(move |s, w, h| {
            if let Some(v) = me.upgrade() {
                v.draw(s, w, h);
            }
        });
        let me = self.me.clone();
        c.on_resize(move |_, _| {
            if let Some(v) = me.upgrade() {
                v.set_extent();
                let me = v.me.clone();
                glib::idle_add_local_once(ui::weak(&me, |v| v.host.folio()));
            }
        });
        let me = self.me.clone();
        c.on_zoom(move |f, x, y| {
            if let Some(v) = me.upgrade() {
                let p = v.scale() / strip::PX * 100.0;
                v.zoom_at(Zoom::Percent((p * f).clamp(10.0, 500.0)), x, y);
            }
        });
        c.set_reader(self.clone());
        let k = gtk::EventControllerKey::new();
        k.set_im_context(Some(&self.im));
        let me = self.me.clone();
        k.connect_key_pressed(move |_, key, _, m| me.upgrade().is_some_and(|v| v.key(key, m)).into());
        c.add_controller(k);
        self.im.set_client_widget(Some(c));
        let me = self.me.clone();
        self.im.connect_commit(move |_, s| {
            if let Some(v) = me.upgrade() {
                v.type_text(s);
            }
        });
        let me = self.me.clone();
        self.im.connect_preedit_changed(move |im| {
            if let Some(v) = me.upgrade() {
                v.preedit.replace(im.preedit_string().0.to_string());
                v.canvas.queue_draw();
            }
        });
        let f = gtk::EventControllerFocus::new();
        let me = self.me.clone();
        f.connect_enter(move |_| {
            if let Some(v) = me.upgrade() {
                v.im.focus_in();
                v.wake_caret();
                v.canvas.queue_draw();
            }
        });
        let me = self.me.clone();
        f.connect_leave(move |_| {
            if let Some(v) = me.upgrade() {
                v.im.focus_out();
                v.wake_caret();
                v.canvas.queue_draw();
            }
        });
        c.add_controller(f);

        let click = gtk::GestureClick::builder().button(0).build();
        let me = self.me.clone();
        click.connect_pressed(move |g, n, x, y| {
            let Some(v) = me.upgrade() else { return };
            let m = g.current_event_state();
            match g.current_button() {
                1 => v.press(n, x, y, m),
                3 => {
                    v.canvas.grab_focus();
                    let at = v.on_slide(x, y);
                    let hit = v.ed.borrow_mut().hit(at.0, at.1, 0.004);
                    let known = hit.is_some_and(|id| v.ed.borrow().selected.contains(&id));
                    if !known {
                        v.edit(|e| e.select(hit, false));
                    }
                    // In text that a person edits, the caret goes to the word under the pointer.
                    let text = v.ed.borrow().text;
                    if let Some(t) = text.filter(|t| t.anchor == t.head) {
                        if let Some((q, _)) = v.text_at(t.shape, x, y) {
                            v.edit(|e| e.set_caret(q, q));
                        }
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
                if dx.abs() + dy.abs() > 3.0 {
                    v.drag_to(x + dx, y + dy, g.current_event_state());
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
            let Some(v) = me.upgrade() else { return };
            if v.tool.borrow().is_some() {
                return;
            }
            let open = v.ed.borrow().text;
            let handle = v.handle_at(x, y);
            let name = if handle.is_none() && open.is_some_and(|t| v.on_frame(t.shape, x, y)) {
                "move"
            } else if handle.is_none() && open.and_then(|t| v.text_at(t.shape, x, y)).is_some_and(|t| t.1) {
                "text"
            } else {
                match handle {
                    Some(Handle::Side(s)) => {
                        let t = v.frame_now().map_or(0.0, |f| f.turn);
                        side_cursor(s, t)
                    }
                    Some(Handle::Turn) => "grab",
                    Some(Handle::End(_)) => "crosshair",
                    None => {
                        let at = v.on_slide(x, y);
                        let near = (4.0 / v.place().2) as f32;
                        let hit = v.ed.borrow_mut().hit(at.0, at.1, near);
                        match hit {
                            Some(id) if v.on_words(id, x, y) => v.words_cursor(id),
                            Some(_) => "move",
                            None => "default",
                        }
                    }
                }
            };
            v.canvas.set_cursor_from_name(Some(name));
        });
        c.add_controller(mv);
        let me = self.me.clone();
        self.notes.buffer().connect_changed(move |b| {
            if let Some(v) = me.upgrade().filter(|v| !v.notes_quiet.get()) {
                let t = b.text(&b.start_iter(), &b.end_iter(), false).to_string();
                v.edit(|e| e.set_notes(&t));
            }
        });
    }

    fn menu(&self, x: f64, y: f64) {
        let (n, kind) = {
            let mut e = self.ed.borrow_mut();
            let l = e.chosen();
            (l.len(), l.first().map(|o| o.kind.clone()).unwrap_or_default())
        };
        let mut items: Vec<(&str, &str)> = vec![("Cut", "ed.cut"), ("Copy", "ed.copy"), ("Paste", "ed.paste"), ("", "")];
        if n == 0 {
            items.extend(tools::SLIDE);
        } else {
            match kind.as_str() {
                "table" => items.push(("Edit the table…", "ed.open")),
                "chart" => items.push(("Edit the numbers…", "ed.open")),
                "picture" | "image" => items.extend([("Replace picture…", "ed.picture-replace"), ("Crop…", "ed.crop"), ("Save picture…", "ed.picture-save")]),
                _ => items.push(("Edit text", "ed.open")),
            }
            items.extend([("Duplicate", "ed.duplicate"), ("Delete", "ed.delete"), ("", "")]);
            items.extend(tools::ARRANGE);
            items.extend([("", ""), ("Link…", "ed.link"), ("Description for screen readers…", "ed.alt")]);
        }
        let menu = ui::menu(&items);
        if let Some((_, _, word)) = self.wrong_word() {
            crate::spelling::add_to_menu(&menu, &word, "ed");
        }
        ui::context_menu(&self.canvas, x, y, &menu);
    }

    pub fn zoom_at(&self, z: Zoom, x: f64, y: f64) {
        let old = self.place();
        let q = ((x - old.0) / old.2, (y - old.1) / old.3);
        self.mode.set(z);
        self.set_extent();
        let (w, h) = self.size();
        let k = self.scale();
        self.canvas.scroll_to((PAD + q.0 * w * k - x).max(0.0), (PAD + q.1 * h * k - y).max(0.0));
        self.canvas.queue_draw();
        self.host.folio();
    }

    // ---------------------------------------------------------------- clipboard

    pub fn copy(&self, cut: bool) {
        let text = self.ed.borrow().text.is_some();
        if text {
            let t = self.ed.borrow().selected_text();
            if !t.is_empty() {
                self.canvas.clipboard().set_text(&t);
                if cut {
                    self.edit(|e| e.erase(false, false));
                }
            }
            return;
        }
        let made = self.ed.borrow_mut().copy();
        if let Some((clip, words)) = made {
            // The words let other programs paste something useful.
            let words = if words.is_empty() { "\u{200B}".to_string() } else { words };
            self.canvas.clipboard().set_text(&words);
            CLIP.with(|c| c.replace(Some((clip, words))));
            if cut {
                self.edit(DeckEdit::delete_objects);
            }
        }
    }

    pub fn paste(&self, plain: bool) {
        let Some(me) = self.me.upgrade() else { return };
        let clip = self.canvas.clipboard();
        glib::spawn_future_local(async move {
            let f = clip.formats();
            if f.contains_type(glib::Type::STRING) {
                let Ok(Some(t)) = clip.read_text_future().await else { return };
                let own = CLIP.with(|c| c.borrow().clone()).filter(|c| c.1 == t);
                if me.ed.borrow().text.is_some() {
                    me.edit(|e| e.insert(&t, 0));
                } else if let Some((c, _)) = own.filter(|_| !plain) {
                    if !me.edit(|e| e.paste(&c)) {
                        me.host.say("These objects come from another kind of presentation, so only their text can be pasted.");
                    }
                } else if !t.trim().is_empty() && t != "\u{200B}" {
                    me.edit(|e| {
                        e.add_text_box(None);
                        e.insert(t.trim_end(), 0);
                    });
                }
            } else if f.contains_type(gdk::Texture::static_type()) {
                if let Ok(Some(t)) = clip.read_texture_future().await {
                    me.insert_picture(t.save_to_png_bytes().to_vec());
                }
            }
        });
    }

    pub fn image_input(&self, bytes: Vec<u8>) -> Option<ImageInput> {
        let b = ui::office_picture(bytes)?;
        let (w, h) = documents_core::office_logic::picture_size(&b)?;
        let ext = if b.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
        Some(ImageInput { bytes: b, ext: ext.into(), w_px: w, h_px: h })
    }

    pub fn insert_picture(&self, bytes: Vec<u8>) {
        match self.image_input(bytes) {
            Some(i) => _ = self.edit(|e| e.add_picture(&i)),
            None => self.host.say("Voffice cannot read this picture."),
        }
    }
}

struct Frame {
    rect: Rect,
    turn: f32,
    many: bool,
    line: Option<(Point, Point)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Handle {
    Side((i32, i32)),
    Turn,
    End(bool),
}

/// A small box has handles only at its corners.
fn has_handle(side: (i32, i32), w: f64, h: f64) -> bool {
    !((side.0 == 0 && w < 40.0) || (side.1 == 0 && h < 40.0))
}

const SIDES: [(i32, i32); 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

fn side_cursor(s: (i32, i32), turn: f32) -> &'static str {
    let a = f64::from(s.1).atan2(f64::from(s.0)).to_degrees() + f64::from(turn);
    ["ew-resize", "nwse-resize", "ns-resize", "nesw-resize"][((a / 45.0).round() as i64).rem_euclid(4) as usize]
}

/// A line that goes only across, down or at 45 degrees.
fn straight(a: Point, b: Point, w: f32, h: f32) -> Point {
    let (dx, dy) = ((b.x - a.x) * w, (b.y - a.y) * h);
    let k = (dy.atan2(dx) / std::f32::consts::FRAC_PI_4).round() * std::f32::consts::FRAC_PI_4;
    let l = dx.hypot(dy);
    Point::new(a.x + l * k.cos() / w, a.y + l * k.sin() / h)
}

/// Turns the context as the text of a shape is turned in it (text that runs down, a shape that stands on its head).
fn turn_text(cr: &gtk::cairo::Context, sh: &SShape, p: (f64, f64, f64, f64), k: f64) {
    let (x, y) = (p.0 + f64::from(sh.x) * p.2, p.1 + f64::from(sh.y) * p.3);
    cr.translate(x, y);
    slide_text::enter(cr, sh, f64::from(sh.w) * p.2 / k, f64::from(sh.h) * p.3 / k, k);
    cr.translate(-x, -y);
}

fn turn(cr: &gtk::cairo::Context, sh: &SShape, p: (f64, f64, f64, f64)) {
    turn_rect(cr, Rect::new(sh.x, sh.y, sh.w, sh.h), sh.rotation, p);
}

fn turn_rect(cr: &gtk::cairo::Context, r: Rect, deg: f32, p: (f64, f64, f64, f64)) {
    if deg != 0.0 {
        let (cx, cy) = (p.0 + f64::from(r.cx()) * p.2, p.1 + f64::from(r.cy()) * p.3);
        cr.translate(cx, cy);
        cr.rotate(f64::from(deg).to_radians());
        cr.translate(-cx, -cy);
    }
}

impl Reader for DeckView {
    fn text(&self) -> String {
        let e = self.ed.borrow();
        match e.text {
            Some(_) => e.lines().iter().map(|l| l.words()).collect::<Vec<_>>().join("\n"),
            None => e.slide_words(e.slide()).join("\n"),
        }
    }
    fn caret(&self) -> u32 {
        let e = self.ed.borrow();
        let Some(t) = e.text else { return 0 };
        let before: usize = e.lines().iter().take(t.head.0).map(|l| l.words().chars().count() + 1).sum();
        (before + e.lines().get(t.head.0).and_then(|l| l.words().get(..t.head.1)).map_or(0, |s| s.chars().count())) as u32
    }
    fn selection(&self) -> Option<(u32, u32)> {
        let e = self.ed.borrow();
        let (a, b) = e.text?.range();
        let at = |p: (usize, usize)| (e.lines().iter().take(p.0).map(|l| l.words().chars().count() + 1).sum::<usize>() + e.lines().get(p.0).and_then(|l| l.words().get(..p.1)).map_or(0, |s| s.chars().count())) as u32;
        (a != b).then(|| (at(a), at(b)))
    }
}

impl Editor for DeckView {
    fn view(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn tools(&self) -> Option<gtk::Widget> {
        self.tools.borrow().as_ref().map(|t| t.root.clone())
    }
    fn side(&self) -> Option<gtk::Widget> {
        self.thumbs.borrow().as_ref().map(|t| t.root.clone())
    }
    fn short(&self, low: bool) {
        // Notes that are there already stay one command away.
        self.notes_show(!low);
    }

    fn side_first(&self) -> bool {
        true
    }
    fn actions(&self) -> gio::SimpleActionGroup {
        self.actions.clone()
    }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) {
        let copy = self.ed.borrow_mut().file().copy();
        f(&mut Content::Slides(copy));
    }
    fn revision(&self) -> u64 {
        self.ed.borrow().revision()
    }
    fn undo(&self) {
        if self.ed.borrow_mut().undo() {
            self.all_new();
            self.show_notes();
            self.changed();
        }
    }
    fn redo(&self) {
        if self.ed.borrow_mut().redo() {
            self.all_new();
            self.show_notes();
            self.changed();
        }
    }
    fn can(&self) -> (bool, bool) {
        let e = self.ed.borrow();
        (e.can_undo(), e.can_redo())
    }
    fn zoom(&self, z: Zoom) {
        let now = self.scale() / strip::PX * 100.0;
        let z = match z {
            Zoom::In => Zoom::Percent(strip::step(now, true)),
            Zoom::Out => Zoom::Percent(strip::step(now, false)),
            z => z,
        };
        self.zoom_at(z, f64::from(self.canvas.width()) / 2.0, f64::from(self.canvas.height()) / 2.0);
    }
    fn folio(&self) -> Folio {
        let e = self.ed.borrow();
        let n = e.selected.len();
        let count = if n > 1 { tf!("{n} objects", n = n) } else if e.this().hidden { "Hidden slide".into() } else { String::new() };
        Folio { place: tf!("Slide {a} of {b}", a = e.slide() + 1, b = e.deck().slides.len()), count, zoom: self.scale() / strip::PX * 100.0 }
    }
    fn go(&self, place: &str) {
        if let Ok(n) = place.trim().parse::<usize>() {
            self.go_slide(n.max(1) - 1);
        }
    }
    fn find(&self, q: &Query, step: i32) -> (usize, usize) {
        let rev = self.ed.borrow().revision();
        let now = Some((q.clone(), rev));
        if *self.hits_for.borrow() != now {
            let l = if q.text.is_empty() { Vec::new() } else { self.ed.borrow().find(&q.text, q.case, q.whole) };
            self.hits.replace(l);
            self.hits_for.replace(now);
        }
        let hits = self.hits.borrow().clone();
        self.canvas.queue_draw();
        if hits.is_empty() {
            return (0, 0);
        }
        let me = {
            let e = self.ed.borrow();
            e.text.map_or((e.slide(), 0, 0, 0, 0), |t| (e.slide(), t.shape, t.range().0 .0, t.range().0 .1, t.range().1 .1))
        };
        let at = hits.iter().position(|h| *h == me);
        let k = match (step, at) {
            (0, Some(k)) => k,
            (s, Some(k)) if s > 0 => (k + 1) % hits.len(),
            (_, Some(k)) => (k + hits.len() - 1) % hits.len(),
            (s, None) if s < 0 => hits.iter().rposition(|h| *h <= me).unwrap_or(hits.len() - 1),
            _ => hits.iter().position(|h| *h >= me).unwrap_or(0),
        };
        self.edit(|e| e.show(hits[k]));
        (k + 1, hits.len())
    }
    fn can_replace(&self) -> bool {
        true
    }
    fn replace(&self, q: &Query, with: &str) {
        self.find(q, 0);
        if self.ed.borrow().text.is_some_and(|t| t.anchor != t.head) {
            self.edit(|e| if with.is_empty() { e.erase(false, false) } else { e.insert(with, 0) });
        }
        self.find(q, 0);
    }
    fn replace_all(&self, q: &Query, with: &str) -> usize {
        let n = self.edit_all(|e| e.replace_all(&q.text, with, q.case, q.whole));
        self.find(q, 0);
        n
    }
    fn pages(&self) -> Result<Box<dyn Pages>, String> {
        Ok(Box::new(DeckPages::new(self.ed.borrow().deck().clone(), false)))
    }
    fn focus(&self) {
        self.canvas.grab_focus();
    }
    fn restyle(&self) {
        self.canvas.queue_draw();
    }
}
