//! The document view: pages on a desk, the caret, the selection, the keyboard and the mouse.

mod commands;
mod dialogs;
mod equation;
pub use panel::author;
mod merge;
mod panel;
mod tools;

pub use dialogs::clean_link;

use crate::i18n::t;
use crate::tf;
use crate::brand;
use crate::canvas::{Canvas, Reader};
use crate::editor::{Editor, Folio, Host, Pressed, Query};
use crate::strip::{self, Strip, Tiles, Zoom, PX};
use crate::ui::{self, Later};
use documents_core::doc::art::Art;
use documents_core::doc::{Doc, Para};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Duration;
use voffice_draw::export::{DocPages, Pages};
use voffice_draw::word::{paint, Addr, DocLayout, Item, Layouter, Pos, View};
use documents_core::edit::word::{Kind, WordEdit};
use documents_core::macros::press::Press;
use documents_core::macros::remote::Work;
use voffice_files::Content;

pub struct WordView {
    me: Weak<WordView>,
    pub host: Rc<Host>,
    pub ed: RefCell<WordEdit>,
    layouter: RefCell<Layouter>,
    layout: RefCell<Rc<DocLayout>>,
    strip: RefCell<Strip>,
    tiles: RefCell<Tiles>,
    pub canvas: Canvas,
    scroller: gtk::ScrolledWindow,
    pub actions: gio::SimpleActionGroup,
    mode: Cell<Zoom>,
    /// Nobody picked a zoom in this window yet.
    auto: Cell<bool>,
    /// Goes up when something changes that every page shows (headers, the page colour).
    chrome: Cell<u64>,
    /// The x that Up and Down keep to.
    goal: Cell<Option<f64>>,
    caret_on: Cell<bool>,
    blink: RefCell<Option<glib::SourceId>>,
    im: gtk::IMMulticontext,
    preedit: RefCell<String>,
    pub show_changes: Cell<bool>,
    pub show_hidden: Cell<bool>,
    hits: RefCell<Vec<(Pos, Pos)>>,
    hits_for: RefCell<Option<(Query, u64)>>,
    more: Later,
    slow: Later,
    drag_scroll: RefCell<Option<glib::SourceId>>,
    pointer: Cell<(f64, f64)>,
    /// The drag of a picture's corner: (paragraph, first share of the width, first x).
    resize: Cell<Option<(usize, f32, f64)>>,
    tools: RefCell<Option<tools::Tools>>,
    panel: RefCell<Option<panel::Panel>>,
    merge: merge::Merge,
    read_cache: RefCell<Option<(u64, Rc<(String, Vec<(Addr, u32)>)>)>>,
    /// The caret is in a word that the person types now: it gets no wavy line yet.
    typing: Cell<bool>,
    /// The wrong word that the menu is for.
    wrong: RefCell<Option<(Addr, std::ops::Range<usize>, String)>>,
}

thread_local! {
    /// The last copied part of a document, with its formats.
    static CLIP: RefCell<Option<(String, Vec<Para>)>> = const { RefCell::new(None) };
}

impl WordView {
    pub fn new(doc: Doc, host: Rc<Host>) -> Rc<WordView> {
        let canvas = Canvas::new(gtk::AccessibleRole::TextBox, "Document");
        canvas.update_property(&[gtk::accessible::Property::MultiLine(true)]);
        canvas.set_cursor_from_name(Some("text"));
        let scroller = canvas.scroller();
        let mut ed = WordEdit::new(doc);
        ed.author = author();
        let view = View { show_changes: true, show_hidden: false };
        let mut layouter = Layouter::default();
        let layout = layouter.run(&ed.doc, view, Some(Duration::from_millis(120)));
        let v = Rc::new_cyclic(|me| WordView {
            me: me.clone(),
            host,
            ed: RefCell::new(ed),
            layouter: RefCell::new(layouter),
            layout: RefCell::new(Rc::new(layout)),
            strip: Default::default(),
            tiles: Default::default(),
            canvas,
            scroller,
            actions: gio::SimpleActionGroup::new(),
            mode: Cell::new(crate::settings::first_zoom()),
            auto: Cell::new(true),
            chrome: Cell::new(0),
            goal: Cell::new(None),
            caret_on: Cell::new(true),
            blink: RefCell::new(None),
            im: gtk::IMMulticontext::new(),
            preedit: Default::default(),
            show_changes: Cell::new(true),
            show_hidden: Cell::new(false),
            hits: Default::default(),
            hits_for: Default::default(),
            more: Later::default(),
            slow: Later::default(),
            drag_scroll: RefCell::new(None),
            pointer: Cell::new((0.0, 0.0)),
            resize: Cell::new(None),
            tools: RefCell::new(None),
            panel: RefCell::new(None),
            merge: merge::Merge::new(),
            read_cache: RefCell::new(None),
            typing: Cell::new(false),
            wrong: RefCell::new(None),
        });
        v.connect();
        commands::add(&v);
        merge::add(&v);
        v.tools.replace(Some(tools::Tools::new(&v)));
        v.panel.replace(Some(panel::Panel::new(&v)));
        v.set_strip();
        v.lay_out_rest();
        v.sync();
        let me = v.weak();
        crate::spelling::watch(move || me.upgrade().inspect(|v| v.canvas.queue_draw()).is_some());
        v
    }

    fn weak(&self) -> Weak<WordView> {
        self.me.clone()
    }

    // ---------------------------------------------------------------- layout

    fn view(&self) -> View {
        View { show_changes: self.show_changes.get(), show_hidden: self.show_hidden.get() }
    }

    fn lay_out(&self, ms: u64) {
        let l = self.layouter.borrow_mut().run(&self.ed.borrow().doc, self.view(), Some(Duration::from_millis(ms)));
        let grow = !l.done && l.pages.len() < self.layout.borrow().pages.len();
        if grow && self.layout.borrow().done {
            // The time ran out before the end: finish now, so that the pages do not jump.
            let l = self.layouter.borrow_mut().run(&self.ed.borrow().doc, self.view(), None);
            self.layout.replace(Rc::new(l));
        } else {
            self.layout.replace(Rc::new(l));
        }
        self.set_strip();
        self.lay_out_rest();
    }

    /// A long document appears at once, and its last pages come while the user reads the first ones.
    fn lay_out_rest(&self) {
        if self.layout.borrow().done {
            return;
        }
        let me = self.weak();
        self.more.run(5, move || {
            if let Some(v) = me.upgrade() {
                v.lay_out(40);
                v.host.folio();
            }
        });
    }

    fn layout(&self) -> Rc<DocLayout> {
        self.layout.borrow().clone()
    }

    fn first_mode(&self, w: f64) -> Zoom {
        let l = self.layout();
        crate::settings::first_zoom_in(strip::usual(&(0..l.pages.len()).map(|p| l.size(p)).collect::<Vec<_>>()).0, w)
    }

    fn percent(&self) -> f64 {
        let l = self.layout();
        let (w, h) = strip::usual(&(0..l.pages.len()).map(|p| l.size(p)).collect::<Vec<_>>());
        let (vw, vh) = (f64::from(self.canvas.width().max(200)), f64::from(self.canvas.height().max(200)));
        match self.mode.get() {
            Zoom::Width => ((vw - 2.0 * strip::PAD) / (w * PX) * 100.0).clamp(10.0, 500.0),
            Zoom::Page => ((vw - 2.0 * strip::PAD) / (w * PX)).min((vh - 2.0 * strip::PAD) / (h * PX)).clamp(0.1, 5.0) * 100.0,
            Zoom::Percent(p) => p,
            _ => 100.0,
        }
    }

    fn set_strip(&self) {
        let l = self.layout();
        let s = Strip::new((0..l.pages.len()).map(|p| l.size(p)).collect(), self.percent() / 100.0 * PX);
        let size = (s.width, s.height);
        self.strip.replace(s);
        self.canvas.set_pages(size.0, size.1);
    }

    /// Call after every change of the document.
    pub fn changed(&self) {
        self.lay_out(60);
        self.goal.set(None);
        self.typing.set(true);
        self.reveal_caret();
        self.sync();
        self.host.changed();
        self.canvas.update_contents(gtk::AccessibleTextContentChange::Insert, 0, 0);
        let me = self.weak();
        self.slow.run(400, move || {
            if let Some(v) = me.upgrade() {
                if let Some(p) = &*v.panel.borrow() {
                    p.refresh(&v);
                }
                v.host.folio();
            }
        });
    }

    /// Something that every page shows changed too.
    pub fn changed_all(&self) {
        self.chrome.set(self.chrome.get() + 1);
        self.changed();
    }

    /// Call after every move of the selection.
    pub fn moved(&self) {
        self.typing.set(false);
        self.reveal_caret();
        self.sync();
        self.host.folio();
    }

    fn sync(&self) {
        self.wake_caret();
        if let Some(t) = &*self.tools.borrow() {
            t.sync(self);
        }
        self.canvas.update_caret_position();
        self.canvas.update_selection_bound();
        self.canvas.queue_draw();
    }

    /// Runs a step of the editor and shows the result.
    pub fn edit<T>(&self, f: impl FnOnce(&mut WordEdit) -> T) -> T {
        let before = self.ed.borrow().revision();
        let out = f(&mut self.ed.borrow_mut());
        if self.ed.borrow().revision() != before {
            self.changed();
        } else {
            self.moved();
        }
        out
    }

    // ---------------------------------------------------------------- caret

    fn wake_caret(&self) {
        self.caret_on.set(true);
        if let Some(id) = self.blink.borrow_mut().take() {
            id.remove();
        }
        let s = self.canvas.settings();
        if !s.is_gtk_cursor_blink() || !self.canvas.has_focus() {
            return;
        }
        let half = (s.gtk_cursor_blink_time() / 2).clamp(200, 2000) as u64;
        let me = self.weak();
        let id = glib::timeout_add_local(Duration::from_millis(half), move || {
            let Some(v) = me.upgrade() else { return glib::ControlFlow::Break };
            v.caret_on.set(!v.caret_on.get());
            v.canvas.queue_draw();
            glib::ControlFlow::Continue
        });
        self.blink.replace(Some(id));
    }

    /// The caret's box in the content.
    fn caret_box(&self, p: Pos) -> Option<(f64, f64, f64)> {
        let c = self.layout().caret(p)?;
        let s = self.strip.borrow();
        if c.page >= s.len() {
            return None;
        }
        let (x, y, _, _) = s.rect(c.page, f64::from(self.canvas.width()));
        Some((x + c.x * s.zoom, y + c.y * s.zoom, c.h * s.zoom))
    }

    pub fn reveal_caret(&self) {
        let head = self.ed.borrow().head;
        if self.layout().caret(head).is_none() && !self.layout.borrow().done {
            let l = self.layouter.borrow_mut().run(&self.ed.borrow().doc, self.view(), None);
            self.layout.replace(Rc::new(l));
            self.set_strip();
        }
        if let Some((x, y, h)) = self.caret_box(head) {
            self.canvas.reveal(x, y, 2.0, h, 24.0);
            let (sx, sy) = self.canvas.scroll();
            self.im.set_cursor_location(&gdk::Rectangle::new((x - sx) as i32, (y - sy) as i32, 1, h as i32));
        }
    }

    /// Shows a paragraph at the top of the window.
    pub fn show_para(&self, i: usize) {
        let p = self.ed.borrow().start_of(i);
        self.ed.borrow_mut().select(p, p);
        self.moved();
        if let Some((_, y, _)) = self.caret_box(p) {
            let (x, _) = self.canvas.scroll();
            self.canvas.scroll_to(x, (y - 40.0).max(0.0));
        }
        self.canvas.grab_focus();
    }

    // ---------------------------------------------------------------- drawing

    fn draw(&self, snap: &gtk::Snapshot, w: f64, h: f64) {
        let l = self.layout();
        let strip = self.strip.borrow();
        let ed = self.ed.borrow();
        let (sx, sy) = self.canvas.scroll();
        let scale = f64::from(self.canvas.scale_factor());
        let z = strip.zoom;
        let rect = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        let edge = brand::color(if brand::high_contrast() { brand::RULE_STRONG } else { brand::RULE });
        let doc = &ed.doc;
        let total = [&doc.header, &doc.footer, &doc.first_header, &doc.first_footer, &doc.even_header, &doc.even_footer].iter().any(|t| t.contains("{PAGES}"));
        let vis: Vec<usize> = strip.visible(sy, sy + h).collect();
        let origin = |p: usize| {
            let r = strip.rect(p, w);
            (r.0 - sx, r.1 - sy, r.2, r.3)
        };
        for &p in &vis {
            if p >= l.pages.len() {
                break;
            }
            let (x, y, pw, ph) = origin(p);
            snap.append_color(&brand::rgba(0x1400_0000), &rect(x, y + 1.0, pw, ph + 2.0));
            snap.append_color(&edge, &rect(x - 1.0, y - 1.0, pw + 2.0, ph + 2.0));
            let key = l.signature(p) ^ (self.chrome.get() << 40) ^ ((p as u64) << 20) ^ if total { (l.pages.len() as u64) << 50 } else { 0 };
            self.tiles.borrow_mut().paint(snap, key, (x, y, pw, ph), z, scale, (w, h), &|cr| paint::page(cr, doc, &l, p));
        }
        let mark = |list: Vec<(usize, f64, f64, f64, f64)>, c: &gdk::RGBA| {
            for (p, x, y, bw, bh) in list {
                if vis.contains(&p) {
                    let o = origin(p);
                    snap.append_color(c, &rect(o.0 + x * z, o.1 + y * z, (bw * z).max(2.0), bh * z));
                }
            }
        };
        let range = ed.range();
        let shown = |a: &Pos, b: &Pos| {
            let first = l.page_of(a.at.para).unwrap_or(0);
            let last = l.caret(*b).map_or(first, |c| c.page);
            vis.first().is_some_and(|v| *v <= last) && vis.last().is_some_and(|v| *v >= first)
        };
        for (a, b) in self.hits.borrow().iter().filter(|(a, b)| shown(a, b)) {
            let mut c = brand::rgba(0xFFFF_B089);
            c.set_alpha(if (*a, *b) == range { 0.0 } else { 0.45 });
            mark(l.marked(*a, *b), &c);
        }
        if ed.has_selection() {
            let mut c = brand::rgba(0xFFC4_421A);
            c.set_alpha(if self.canvas.has_focus() { 0.30 } else { 0.18 });
            mark(l.marked(range.0, range.1), &c);
        }
        self.waves(snap, &l, &vis, z, &origin);
        // Small marks beside the paragraphs with comments.
        let ink = brand::color(brand::RED);
        for c in doc.comments.iter().filter(|c| c.parent.is_none() && !c.done) {
            let Some(pl) = c.para.and_then(|p| l.caret(Pos::new(Addr::body(p), 0))).filter(|pl| vis.contains(&pl.page)) else { continue };
            let o = origin(pl.page);
            let (cx, cy) = (o.0 + o.2 - 22.0, o.1 + pl.y * z + 2.0);
            snap.append_color(&ink, &rect(cx, cy, 14.0, 10.0));
            snap.append_color(&ink, &rect(cx + 3.0, cy + 10.0, 3.0, 3.0));
        }
        // The frame of a picture or text box that is selected.
        if let Some((p, r)) = self.selected_object().and_then(|i| l.object_rect(i)).filter(|(p, _)| vis.contains(p)) {
            let o = origin(p);
            let (x, y, bw, bh) = (o.0 + r.0 * z, o.1 + r.1 * z, r.2 * z, r.3 * z);
            let c = brand::color(brand::RED);
            for q in [(x - 1.0, y - 1.0, bw + 2.0, 2.0), (x - 1.0, y + bh - 1.0, bw + 2.0, 2.0), (x - 1.0, y, 2.0, bh), (x + bw - 1.0, y, 2.0, bh)] {
                snap.append_color(&c, &rect(q.0, q.1, q.2, q.3));
            }
            snap.append_color(&c, &rect(x + bw - 6.0, y + bh - 6.0, 12.0, 12.0));
            snap.append_color(&brand::rgba(0xFFFF_FFFF), &rect(x + bw - 4.0, y + bh - 4.0, 8.0, 8.0));
        }
        if self.canvas.has_focus() && !ed.has_selection() {
            if let Some((x, y, ch)) = self.caret_box(ed.head) {
                let (x, y) = (x - sx, y - sy);
                let pre = self.preedit.borrow();
                let mut at = x;
                if !pre.is_empty() {
                    let f = ed.typing_format();
                    let d = voffice_draw::fonts::desc(f.font.as_deref(), if f.size > 0.0 { f64::from(f.size) } else { 11.0 } * z, f.b, f.i);
                    let t = voffice_draw::fonts::layout(&pre, &d);
                    let (tw, th) = voffice_draw::fonts::size(&t);
                    let cr = snap.append_cairo(&rect(x, y, tw + 2.0, th.max(ch) + 2.0));
                    cr.set_source_rgb(1.0, 1.0, 1.0);
                    let _ = cr.paint();
                    cr.set_source_rgb(0.0, 0.0, 0.0);
                    cr.move_to(x, y);
                    pangocairo::functions::show_layout(&cr, &t);
                    cr.rectangle(x, y + th, tw, 1.0);
                    let _ = cr.fill();
                    at += tw;
                }
                if self.caret_on.get() {
                    snap.append_color(&brand::rgba(0xFFC4_421A), &rect(at - 0.5, y, 2.0, ch));
                }
            }
        }
    }

    /// The wrong words of a paragraph.
    fn faults(ed: &WordEdit, at: &Addr) -> Rc<Vec<std::ops::Range<usize>>> {
        crate::spelling::faults(&ed.words_at(at))
    }

    /// The wavy lines under wrong words.
    fn waves(&self, snap: &gtk::Snapshot, l: &DocLayout, vis: &[usize], z: f64, origin: &dyn Fn(usize) -> (f64, f64, f64, f64)) {
        if !crate::spelling::ready() {
            return;
        }
        let ed = self.ed.borrow();
        let now = (self.typing.get() && !ed.has_selection()).then_some(ed.head);
        for &p in vis.iter().filter(|p| **p < l.pages.len()) {
            let o = origin(p);
            for w in l.waves(p, &mut |at| Self::faults(&ed, at)) {
                if now.is_some_and(|n| n.at == w.at && w.word.start <= n.off && n.off <= w.word.end) {
                    continue;
                }
                let step = (w.size * z * 0.13).clamp(1.2, 4.0);
                ui::wave(snap, o.0 + w.x * z, o.1 + w.y * z + step * 0.9, w.width * z, step);
            }
        }
    }

    /// The wrong word at a place.
    fn wrong_at(&self, pos: Pos) -> Option<(Addr, std::ops::Range<usize>, String)> {
        let ed = self.ed.borrow();
        let r = Self::faults(&ed, &pos.at).iter().find(|r| r.start <= pos.off && pos.off <= r.end)?.clone();
        let word = ed.text_at(&pos.at).get(r.clone())?.to_string();
        Some((pos.at, r, word))
    }

    /// Puts a word in the place of the wrong one that the menu is for.
    pub fn fix_wrong(&self, with: &str) {
        let Some((at, r, word)) = self.wrong.borrow().clone() else { return };
        // The text can be another one now.
        if self.ed.borrow().text_at(&at).get(r.clone()) != Some(&word) {
            return;
        }
        self.edit(|e| {
            e.select(Pos::new(at, r.start), Pos::new(at, r.end));
            e.insert(with, Kind::Other);
        });
        self.typing.set(false);
    }

    pub fn wrong_word(&self) -> Option<String> {
        self.wrong.borrow().as_ref().map(|w| w.2.clone())
    }

    /// The picture, text box or table that is selected as a whole.
    pub fn selected_object(&self) -> Option<usize> {
        let e = self.ed.borrow();
        let (a, b) = e.range();
        (a.at.cell.is_none() && a.at == b.at && a.off != b.off && e.doc.paras[a.at.para].is_block()).then_some(a.at.para)
    }

    // ---------------------------------------------------------------- mouse

    /// The place in the document under a point of the window: page, and points on it.
    fn at(&self, x: f64, y: f64) -> Option<(usize, f64, f64)> {
        let (sx, sy) = self.canvas.scroll();
        self.strip.borrow().at(x + sx, y + sy, f64::from(self.canvas.width()))
    }

    fn pos_at(&self, x: f64, y: f64) -> Option<voffice_draw::word::flow::Hit> {
        let (p, x, y) = self.at(x, y)?;
        self.layout().hit(p, x, y)
    }

    fn on_corner(&self, x: f64, y: f64) -> Option<usize> {
        let i = self.selected_object()?;
        self.ed.borrow().doc.paras[i].image.as_ref()?;
        let (p, r) = self.layout().object_rect(i)?;
        let (q, px, py) = self.at(x, y)?;
        let near = 10.0 / self.strip.borrow().zoom;
        (p == q && (px - r.0 - r.2).abs() < near && (py - r.1 - r.3).abs() < near).then_some(i)
    }

    /// A button under a point that starts a macro, or a field that starts one with a double click (`n` is 2).
    fn button_at(&self, n: i32, x: f64, y: f64) -> Option<Pressed> {
        let (page, px, py) = self.at(x, y)?;
        let (l, e) = (self.layout(), self.ed.borrow());
        let made = |press: Press, art: Option<&Art>, kept: Option<&str>| {
            let own = match art { Some(Art::Shapes(d)) => d.control.as_ref().map(|c| c.name.clone()), _ => None };
            let name = own.or_else(|| kept.map(str::to_string)).unwrap_or_default();
            Pressed { press, module: String::new(), name, text: art.map(Art::text).unwrap_or_default() }
        };
        for (para, k) in l.floats_at(page, px, py) {
            let Some(f) = e.doc.paras.get(para).and_then(|p| p.floats().get(k)) else { continue };
            if let Some(press) = Press::of_float(f) {
                let name = if let Press::Control(c) = &press { Some(c.clone()) } else { None };
                return Some(made(press, Some(&f.art), name.as_deref()));
            }
        }
        let hit = l.hit(page, px, py)?;
        let mut from = 0;
        for r in &e.para(&hit.pos.at)?.runs {
            let end = from + r.text.len();
            if from <= hit.pos.off && hit.pos.off <= end && (r.art.is_some() || r.object.is_some() || n == 2) {
                if let Some(press) = Press::of_run(r).filter(|_| l.is_on(page, (px, py), Pos::new(hit.pos.at, from), end)) {
                    let name = if let Press::Control(c) = &press { Some(c.clone()) } else { None };
                    return Some(made(press, r.art.as_ref().map(|a| &a.art), name.as_deref()));
                }
            }
            from = end;
        }
        None
    }

    fn press(&self, n: i32, x: f64, y: f64, shift: bool, ctrl: bool) {
        self.canvas.grab_focus();
        self.im.reset();
        if n <= 2 && !ctrl && !shift && self.host.press(|| self.button_at(n, x, y)) {
            return;
        }
        if let Some(i) = self.on_corner(x, y) {
            let frac = self.ed.borrow().doc.paras[i].image.as_ref().map_or(1.0, |m| m.frac);
            self.resize.set(Some((i, frac, x)));
            return;
        }
        let Some(hit) = self.pos_at(x, y) else { return };
        if n >= 2 && self.double_click(x, y, &hit) {
            return;
        }
        if ctrl {
            if let Some(link) = self.link_at(hit.pos) {
                self.follow_link(&link);
                return;
            }
        }
        {
            let mut e = self.ed.borrow_mut();
            let (a, b) = match (n, hit.object) {
                (_, Some(i)) => (Pos::new(Addr::body(i), 0), Pos::new(Addr::body(i), 1)),
                (2, _) => {
                    let t = e.text_at(&hit.pos.at);
                    let (a, b) = documents_core::edit::text::word_at(&t, hit.pos.off);
                    (Pos::new(hit.pos.at, a), Pos::new(hit.pos.at, b))
                }
                (n, _) if n >= 3 => (Pos::new(hit.pos.at, 0), Pos::new(hit.pos.at, e.text_at(&hit.pos.at).len())),
                _ => (hit.pos, hit.pos),
            };
            let anchor = if shift && n == 1 { e.anchor } else { a };
            e.select(anchor, b);
        }
        self.goal.set(None);
        self.sync();
        self.host.folio();
    }

    /// Double clicks that open something: a header, a note, a text box. True when one did.
    fn double_click(&self, x: f64, y: f64, hit: &voffice_draw::word::flow::Hit) -> bool {
        let Some((page, px, py)) = self.at(x, y) else { return false };
        let l = self.layout();
        let me = self.me.upgrade();
        let Some(me) = me else { return false };
        for it in &l.pages[page.min(l.pages.len() - 1)].items {
            if let Item::Note { lay, .. } = it {
                let r = it.rect();
                if px >= r.0 && px <= r.0 + r.2 && py >= r.1 && py <= r.1 + r.3 {
                    let t = lay.layout.text();
                    let foot: String = t.chars().take_while(|c| documents_core::doc::notes::is_sup(*c)).collect();
                    let (end, k) = if foot.is_empty() {
                        (true, documents_core::doc::endnotes::number(&t.chars().take_while(|c| documents_core::doc::endnotes::is_mark_char(*c)).collect::<String>()))
                    } else {
                        (false, documents_core::doc::notes::number(&foot))
                    };
                    if k > 0 {
                        dialogs::note(&me, end, k as usize);
                        return true;
                    }
                }
            }
        }
        if hit.object.is_none() {
            self.ed.borrow_mut().select(hit.pos, hit.pos);
            let found = self.ed.borrow().equation();
            let (sx, _) = self.canvas.scroll();
            let on = found.is_some_and(|(a, b, _)| self.caret_box(a).zip(self.caret_box(b)).is_some_and(|(a, b)| a.0 <= x + sx && x + sx <= b.0));
            if on {
                equation::open(&me);
                return true;
            }
        }
        if let Some(i) = hit.object {
            if self.ed.borrow().doc.paras[i].text_box.is_some() {
                dialogs::text_box(&me, Some(i));
                return true;
            }
            return false;
        }
        if !hit.inside && (py < f64::from(l.setup(page).top) || py > l.size(page).1 - f64::from(l.setup(page).bottom)) {
            dialogs::headers(&me);
            return true;
        }
        false
    }

    fn drag_to(&self, x: f64, y: f64) {
        self.pointer.set((x, y));
        if let Some((i, frac, x0)) = self.resize.get() {
            let l = self.layout();
            let width = f64::from(l.setup(l.page_of(i).unwrap_or(0)).text_width()) * self.strip.borrow().zoom;
            let f = (f64::from(frac) + (x - x0) / width).clamp(0.03, 1.0) as f32;
            self.edit(|e| {
                e.change_para(i, Kind::Live(40), |p| {
                    if let Some(m) = &mut p.image {
                        m.frac = f;
                    }
                })
            });
            return;
        }
        if let Some(h) = self.pos_at(x, y) {
            let mut e = self.ed.borrow_mut();
            let a = e.anchor;
            if e.head != h.pos {
                e.select(a, h.pos);
                drop(e);
                self.sync();
                self.host.folio();
            }
        }
        // Outside of the window the document moves on.
        let h = f64::from(self.canvas.height());
        let out = y < 0.0 || y > h;
        if out && self.drag_scroll.borrow().is_none() {
            let me = self.weak();
            let id = glib::timeout_add_local(Duration::from_millis(30), move || {
                let Some(v) = me.upgrade() else { return glib::ControlFlow::Break };
                let (x, y) = v.pointer.get();
                let h = f64::from(v.canvas.height());
                let by = if y < 0.0 { y } else if y > h { y - h } else { 0.0 };
                if by == 0.0 {
                    v.drag_scroll.replace(None);
                    return glib::ControlFlow::Break;
                }
                let (sx, sy) = v.canvas.scroll();
                v.canvas.scroll_to(sx, sy + (by / 3.0).clamp(-60.0, 60.0));
                if let Some(hit) = v.pos_at(x, y.clamp(0.0, h)) {
                    let a = v.ed.borrow().anchor;
                    v.ed.borrow_mut().select(a, hit.pos);
                    v.sync();
                }
                glib::ControlFlow::Continue
            });
            self.drag_scroll.replace(Some(id));
        }
    }

    fn drag_end(&self) {
        self.resize.set(None);
        if let Some(id) = self.drag_scroll.borrow_mut().take() {
            id.remove();
        }
        // The middle button pastes what is selected, as in other programs here.
        let e = self.ed.borrow();
        if e.has_selection() && self.selected_object().is_none() {
            let t: Vec<String> = e.copy().iter().map(Para::text).collect();
            self.canvas.primary_clipboard().set_text(&t.join("\n"));
        }
    }

    pub fn link_at(&self, p: Pos) -> Option<String> {
        let e = self.ed.borrow();
        let para = e.para(&p.at)?;
        let mut o = 0;
        para.runs.iter().find(|r| {
            let hit = p.off >= o && p.off < o + r.text.len();
            o += r.text.len();
            hit
        })?.link.clone()
    }

    pub fn follow_link(&self, link: &str) {
        if let Some(name) = link.strip_prefix('#') {
            let to = self.ed.borrow().doc.bookmarks.iter().find(|b| b.name == name).and_then(|b| b.para);
            match to {
                Some(p) => self.show_para(p),
                None => self.host.say("This link goes to a place that is not in the document."),
            }
            return;
        }
        crate::window::open_link(self.host.window().as_ref(), link);
    }

    // ---------------------------------------------------------------- keyboard

    fn type_text(&self, s: &str) {
        self.preedit.borrow_mut().clear();
        self.edit(|e| {
            e.insert(s, Kind::Typing);
            if s == " " {
                e.auto_list();
            }
        });
    }

    fn page_step(&self, down: bool, keep: bool) {
        let h = f64::from(self.canvas.height()) * 0.9;
        let Some((x, y, ch)) = self.caret_box(self.ed.borrow().head) else { return };
        let (sx, sy) = self.canvas.scroll();
        let to = if down { y + h } else { y - h };
        let hit = {
            let s = self.strip.borrow();
            let goal = self.goal.get().map_or(x, |g| s.rect(0, f64::from(self.canvas.width())).0 + g * s.zoom);
            s.at(goal, (to + ch / 2.0).clamp(0.0, s.height - 1.0), f64::from(self.canvas.width())).and_then(|(p, x, y)| self.layout().hit(p, x, y))
        };
        if let Some(hit) = hit {
            self.canvas.scroll_to(sx, sy + if down { h } else { -h });
            let a = if keep { self.ed.borrow().anchor } else { hit.pos };
            self.ed.borrow_mut().select(a, hit.pos);
            self.moved();
        }
    }

    fn key(&self, key: gdk::Key, m: gdk::ModifierType) -> bool {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        if m.contains(gdk::ModifierType::ALT_MASK) {
            return false;
        }
        use gdk::Key as K;
        let rtl = {
            let e = self.ed.borrow();
            let l = self.layout();
            let at = e.head.at;
            let r = l.caret(e.head).map(|c| c.page).and_then(|p| l.frags(p).iter().find(|f| f.at == at).map(|f| f.lay.layout.direction(0) == gtk::pango::Direction::Rtl));
            r.unwrap_or(false)
        };
        let go = |f: &dyn Fn(&WordEdit, Pos) -> Pos, vertical: bool| {
            {
                let mut e = self.ed.borrow_mut();
                let (a, b) = e.range();
                // Left and Right first go to the end of the selection.
                let to = f(&e, e.head);
                let to = if !shift && !vertical && a != b && !ctrl && matches!(key, K::Left | K::Right | K::KP_Left | K::KP_Right) {
                    if matches!(key, K::Left | K::KP_Left) != rtl { a } else { b }
                } else {
                    to
                };
                let anchor = if shift { e.anchor } else { to };
                e.select(anchor, to);
            }
            if !vertical {
                self.goal.set(None);
            }
            self.moved();
        };
        let l = self.layout();
        match key {
            K::Left | K::KP_Left => go(&|e, p| e.step(p, rtl, ctrl), false),
            K::Right | K::KP_Right => go(&|e, p| e.step(p, !rtl, ctrl), false),
            K::Up | K::KP_Up | K::Down | K::KP_Down => {
                let down = matches!(key, K::Down | K::KP_Down);
                if ctrl {
                    go(
                        &|e, p| {
                            if !down && p.off > 0 {
                                return Pos::new(p.at, 0);
                            }
                            let q = e.step(Pos::new(p.at, if down { e.text_at(&p.at).len().max(1) } else { 0 }), down, false);
                            let q = e.fit(q);
                            if down || q.at == p.at { q } else { Pos::new(q.at, 0) }
                        },
                        false,
                    );
                } else {
                    let head = self.ed.borrow().head;
                    let goal = self.goal.get().or_else(|| l.caret(head).map(|c| c.x)).unwrap_or(0.0);
                    self.goal.set(Some(goal));
                    go(
                        &|e, p| {
                            l.vertical(p, down, goal).unwrap_or_else(|| Pos::new(p.at, if down { e.text_at(&p.at).len() } else { 0 }))
                        },
                        true,
                    );
                }
            }
            K::Home | K::KP_Home if ctrl => go(&|_, _| Pos::default(), false),
            K::End | K::KP_End if ctrl => go(&|e, _| Pos::new(Addr::body(e.doc.paras.len() - 1), usize::MAX), false),
            K::Home | K::KP_Home => go(&|_, p| Pos::new(p.at, l.line_ends(p).0), false),
            K::End | K::KP_End => go(&|_, p| Pos::new(p.at, l.line_ends(p).1), false),
            K::Page_Up | K::KP_Page_Up => self.page_step(false, shift),
            K::Page_Down | K::KP_Page_Down => self.page_step(true, shift),
            K::Return | K::KP_Enter | K::ISO_Enter => {
                if ctrl {
                    self.edit(WordEdit::page_break);
                } else if shift {
                    self.edit(WordEdit::line_break);
                } else {
                    self.edit(WordEdit::enter);
                }
            }
            K::BackSpace => self.edit(|e| e.erase(false, ctrl)),
            K::Delete | K::KP_Delete if !shift => self.edit(|e| e.erase(true, ctrl)),
            K::Tab | K::KP_Tab | K::ISO_Left_Tab if !ctrl => {
                let back = shift || key == K::ISO_Left_Tab;
                self.edit(|e| {
                    let list = e.para(&e.head.at).is_some_and(|p| documents_core::doc::lists::is_list(&p));
                    if e.cell().is_some() && !list {
                        e.tab(!back);
                    } else if back || list || (e.has_selection() && e.range().0.at != e.range().1.at) {
                        e.indent(!back);
                    } else {
                        e.insert("\t", Kind::Typing);
                    }
                });
            }
            K::Escape => {
                let mut e = self.ed.borrow_mut();
                if !e.has_selection() {
                    return false;
                }
                let h = e.head;
                e.select(h, h);
                drop(e);
                self.moved();
            }
            K::Menu => {
                if let Some((x, y, h)) = self.caret_box(self.ed.borrow().head) {
                    let (sx, sy) = self.canvas.scroll();
                    self.menu(x - sx, y - sy + h);
                }
            }
            _ => return false,
        }
        true
    }

    fn connect(self: &Rc<WordView>) {
        let c = &self.canvas;
        let me = self.weak();
        c.on_draw(move |s, w, h| {
            if let Some(v) = me.upgrade() {
                v.draw(s, w, h);
            }
        });
        let me = self.weak();
        c.on_resize(move |w, _| {
            if let Some(v) = me.upgrade() {
                // Until the person picks a zoom, a page that is wider than the window takes the width of the window.
                // A tiling desktop makes the window narrow after it opened.
                if v.auto.get() {
                    v.mode.set(v.first_mode(w));
                    v.set_strip();
                    let me = v.weak();
                    glib::idle_add_local_once(ui::weak(&me, |v| v.host.folio()));
                }
                if matches!(v.mode.get(), Zoom::Width | Zoom::Page) {
                    v.set_strip();
                }
            }
        });
        let me = self.weak();
        c.on_zoom(move |f, x, y| {
            if let Some(v) = me.upgrade() {
                v.zoom_at(Zoom::Percent((v.percent() * f).clamp(10.0, 500.0)), x, y);
            }
        });
        c.set_reader(self.clone());

        let k = gtk::EventControllerKey::new();
        k.set_im_context(Some(&self.im));
        let me = self.weak();
        k.connect_key_pressed(move |_, key, _, m| me.upgrade().is_some_and(|v| v.key(key, m)).into());
        c.add_controller(k);
        self.im.set_client_widget(Some(c));
        let me = self.weak();
        self.im.connect_commit(move |_, s| {
            if let Some(v) = me.upgrade() {
                v.type_text(s);
            }
        });
        let me = self.weak();
        self.im.connect_preedit_changed(move |im| {
            if let Some(v) = me.upgrade() {
                v.preedit.replace(im.preedit_string().0.to_string());
                v.canvas.queue_draw();
            }
        });
        let f = gtk::EventControllerFocus::new();
        let me = self.weak();
        f.connect_enter(move |_| {
            if let Some(v) = me.upgrade() {
                v.im.focus_in();
                v.wake_caret();
                v.canvas.queue_draw();
            }
        });
        let me = self.weak();
        f.connect_leave(move |_| {
            if let Some(v) = me.upgrade() {
                v.im.focus_out();
                v.wake_caret();
                v.canvas.queue_draw();
            }
        });
        c.add_controller(f);

        let click = gtk::GestureClick::builder().button(0).build();
        let me = self.weak();
        click.connect_pressed(move |g, n, x, y| {
            let Some(v) = me.upgrade() else { return };
            let m = g.current_event_state();
            match g.current_button() {
                1 => v.press(n, x, y, m.contains(gdk::ModifierType::SHIFT_MASK), m.contains(gdk::ModifierType::CONTROL_MASK)),
                2 => {
                    v.press(1, x, y, false, false);
                    let clip = v.canvas.primary_clipboard();
                    glib::spawn_future_local(async move {
                        if let Ok(Some(t)) = clip.read_text_future().await {
                            v.edit(|e| e.insert(&t, Kind::Other));
                        }
                    });
                }
                3 => {
                    let inside = v.pos_at(x, y).is_some_and(|h| {
                        let e = v.ed.borrow();
                        let (a, b) = e.range();
                        let k = |p: &Pos| (p.at.para, p.at.cell, p.at.sub, p.off);
                        a != b && k(&a) <= k(&h.pos) && k(&h.pos) <= k(&b)
                    });
                    if !inside {
                        v.press(1, x, y, false, false);
                    }
                    v.menu(x, y);
                }
                _ => {}
            }
        });
        c.add_controller(click);
        let drag = gtk::GestureDrag::new();
        let me = self.weak();
        drag.connect_drag_update(move |g, dx, dy| {
            if let (Some(v), Some((x, y))) = (me.upgrade(), g.start_point()) {
                if dx.abs() + dy.abs() > 3.0 {
                    v.drag_to(x + dx, y + dy);
                }
            }
        });
        let me = self.weak();
        drag.connect_drag_end(move |_, _, _| {
            if let Some(v) = me.upgrade() {
                v.drag_end();
            }
        });
        c.add_controller(drag);
        let mv = gtk::EventControllerMotion::new();
        let me = self.weak();
        mv.connect_motion(move |g, x, y| {
            let Some(v) = me.upgrade() else { return };
            let ctrl = g.current_event_state().contains(gdk::ModifierType::CONTROL_MASK);
            let hit = v.pos_at(x, y);
            let link = hit.as_ref().filter(|h| h.inside).and_then(|h| v.link_at(h.pos));
            let name = if v.on_corner(x, y).is_some() {
                "nwse-resize"
            } else if ctrl && link.is_some() || v.host.macros.get() && v.button_at(1, x, y).is_some() {
                "pointer"
            } else if hit.is_some_and(|h| h.object.is_some()) {
                "default"
            } else {
                "text"
            };
            v.canvas.set_cursor_from_name(Some(name));
            v.canvas.set_tooltip_text(link.map(|l| tf!("{l}\nCtrl+click to open", l = l)).as_deref());
        });
        c.add_controller(mv);
    }

    fn menu(&self, x: f64, y: f64) {
        let mut items = vec![("Cut", "ed.cut"), ("Copy", "ed.copy"), ("Paste", "ed.paste"), ("Paste without formats", "ed.paste-plain"), ("", ""), ("Select all", "ed.select-all")];
        if self.ed.borrow().equation().is_some() {
            items.extend([("", ""), ("Change the equation…", "ed.equation")]);
        }
        if self.selected_object().is_some_and(|i| self.ed.borrow().doc.paras[i].image.is_some()) {
            items.extend([("", ""), ("Replace picture…", "ed.picture-replace"), ("Rotate right", "ed.picture-turn"), ("Save picture…", "ed.picture-save")]);
        } else if self.ed.borrow().cell().is_some() {
            items.extend(tools::TABLE);
        } else {
            items.extend([("", ""), ("Link…", "ed.link"), ("Comment…", "ed.comment")]);
        }
        let menu = ui::menu(&items);
        let wrong = if self.ed.borrow().has_selection() { None } else { self.wrong_at(self.ed.borrow().head) };
        if let Some((_, _, word)) = &wrong {
            crate::spelling::add_to_menu(&menu, word, "ed");
        }
        self.wrong.replace(wrong);
        ui::context_menu(&self.canvas, x, y, &menu);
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
        self.host.folio();
    }

    // ---------------------------------------------------------------- clipboard

    fn copy(&self, cut: bool) {
        let ps = self.ed.borrow().copy();
        if ps.is_empty() {
            return;
        }
        let text: Vec<String> = ps
            .iter()
            .map(|p| match (&p.table, &p.text_box) {
                (Some(t), _) => documents_core::core_more::table_plain(&t.rows),
                (_, Some(b)) => b.text.clone(),
                _ => p.text(),
            })
            .collect();
        let text = text.join("\n");
        let part = Doc::new(ps.clone(), self.ed.borrow().doc.looks.clone());
        let html = documents_core::office_more::html_write(&part, "");
        let mut provide = vec![gdk::ContentProvider::for_value(&text.to_value()), gdk::ContentProvider::for_bytes("text/html", &glib::Bytes::from_owned(html.into_bytes()))];
        if let [Para { image: Some(m), .. }] = &ps[..] {
            if let Ok(t) = gdk::Texture::from_bytes(&glib::Bytes::from_owned(m.bytes.clone())) {
                provide.insert(0, gdk::ContentProvider::for_value(&t.to_value()));
            }
        }
        CLIP.with(|c| c.replace(Some((text, ps))));
        let _ = self.canvas.clipboard().set_content(Some(&gdk::ContentProvider::new_union(&provide)));
        if cut {
            self.edit(WordEdit::delete_selection);
        }
    }

    fn paste(&self, plain: bool) {
        let Some(me) = self.me.upgrade() else { return };
        let clip = self.canvas.clipboard();
        glib::spawn_future_local(async move {
            let f = clip.formats();
            if clip.is_local() && !plain {
                // A sheet or a presentation can have copied something since.
                let now = clip.read_text_future().await.ok().flatten().unwrap_or_default();
                if let Some((_, ps)) = CLIP.with(|c| c.borrow().clone()).filter(|c| c.0 == now.as_str()) {
                    me.edit(|e| e.insert_paras(ps, Kind::Other));
                    return;
                }
            }
            if !plain && f.contain_mime_type("text/html") {
                if let Ok((s, _)) = clip.read_future(&["text/html"], glib::Priority::DEFAULT).await {
                    if let Ok(b) = read_all(&s).await {
                        let html = documents_core::office_logic::decode_html(&b);
                        let base = me.ed.borrow().doc.looks.clone();
                        let base = Doc::new(Vec::new(), base);
                        let d = documents_core::docs::bridge::to_doc(&documents_core::docs::html::from_html(&html), Some(&base));
                        let mut ps = d.paras;
                        while ps.len() > 1 && ps.last().is_some_and(|p| !p.is_block() && p.runs.is_empty()) {
                            ps.pop();
                        }
                        if ps.iter().any(|p| p.is_block() || !p.runs.is_empty()) {
                            me.edit(|e| e.insert_paras(ps, Kind::Other));
                            return;
                        }
                    }
                }
            }
            if f.contains_type(glib::Type::STRING) {
                if let Ok(Some(t)) = clip.read_text_future().await {
                    me.edit(|e| e.insert(&t, Kind::Other));
                }
            } else if f.contains_type(gdk::Texture::static_type()) {
                if let Ok(Some(t)) = clip.read_texture_future().await {
                    me.insert_picture(t.save_to_png_bytes().to_vec());
                }
            }
        });
    }

    pub fn insert_picture(&self, bytes: Vec<u8>) {
        let w = f64::from(self.ed.borrow().page_here().text_width());
        let made = ui::office_picture(bytes).and_then(|b| {
            // At its own size (96 dots per inch), but not wider than the text.
            let (pw, _) = documents_core::office_logic::picture_size(&b)?;
            documents_core::doc::Image::from_raw(b, (f64::from(pw) * 0.75 / w).clamp(0.05, 1.0) as f32)
        });
        match made {
            Some(im) => self.edit(|e| e.insert_image(im)),
            None => self.host.say("Voffice cannot read this picture."),
        }
    }

    pub fn page_now(&self) -> usize {
        let e = self.ed.borrow();
        let l = self.layout();
        let (_, y) = self.canvas.scroll();
        let h = f64::from(self.canvas.height());
        let s = self.strip.borrow();
        // The page with the caret, when it shows; else the page that takes most of the window.
        match l.caret(e.head) {
            Some(c) if s.visible(y, y + h).contains(&c.page) => c.page,
            _ => s.current(y, h),
        }
    }
}

pub async fn read_all(s: &gio::InputStream) -> Result<Vec<u8>, glib::Error> {
    let mut out = Vec::new();
    loop {
        let b = s.read_bytes_future(1 << 20, glib::Priority::DEFAULT).await?;
        if b.is_empty() || out.len() > 100_000_000 {
            return Ok(out);
        }
        out.extend_from_slice(&b);
    }
}


impl Reader for WordView {
    fn text(&self) -> String {
        self.read().0.clone()
    }
    fn caret(&self) -> u32 {
        self.offset(self.ed.borrow().head)
    }
    fn selection(&self) -> Option<(u32, u32)> {
        let (a, b) = self.ed.borrow().range();
        (a != b).then(|| (self.offset(a), self.offset(b)))
    }
}

impl WordView {
    /// The text for screen readers, and where each paragraph starts in it.
    fn read(&self) -> Rc<(String, Vec<(Addr, u32)>)> {
        let e = self.ed.borrow();
        if let Some((rev, r)) = &*self.read_cache.borrow() {
            if *rev == e.revision() {
                return r.clone();
            }
        }
        let (mut s, mut at, mut n) = (String::new(), Vec::new(), 0u32);
        let mut add = |a: Addr, t: &str| {
            at.push((a, n));
            s.push_str(t);
            s.push('\n');
            n += t.chars().count() as u32 + 1;
        };
        for (i, p) in e.doc.paras.iter().enumerate() {
            if let Some(t) = &p.table {
                for r in 0..t.rows.len() {
                    for c in 0..t.rows[r].len() {
                        for (k, q) in documents_core::edit::place::cell_paras(t, r, c).iter().enumerate() {
                            add(Addr::cell(i, r, c, k), &q.text());
                        }
                    }
                }
            } else if p.image.is_some() {
                add(Addr::body(i), &t("Picture"));
            } else if let Some(b) = &p.text_box {
                add(Addr::body(i), &b.text);
            } else {
                add(Addr::body(i), &p.text());
            }
        }
        let r = Rc::new((s, at));
        self.read_cache.replace(Some((e.revision(), r.clone())));
        r
    }

    fn offset(&self, p: Pos) -> u32 {
        let r = self.read();
        let k = |a: &Addr| (a.para, a.cell, a.sub);
        let i = r.1.partition_point(|(a, _)| k(a) < k(&p.at));
        let base = r.1.get(i).map_or(0, |x| x.1);
        let t = self.ed.borrow().text_at(&p.at);
        base + t.get(..p.off.min(t.len())).map_or(0, |s| s.chars().count() as u32)
    }
}

impl Editor for WordView {
    fn view(&self) -> gtk::Widget {
        self.scroller.clone().upcast()
    }
    fn tools(&self) -> Option<gtk::Widget> {
        self.tools.borrow().as_ref().map(|t| t.root.clone())
    }
    fn side(&self) -> Option<gtk::Widget> {
        self.panel.borrow().as_ref().map(|p| p.root.clone())
    }
    fn actions(&self) -> gio::SimpleActionGroup {
        self.actions.clone()
    }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) {
        f(&mut Content::Word(Box::new(self.ed.borrow().doc.clone())));
    }
    fn revision(&self) -> u64 {
        self.ed.borrow().revision()
    }
    fn undo(&self) {
        if self.ed.borrow_mut().undo() {
            self.changed_all();
        }
    }
    fn redo(&self) {
        if self.ed.borrow_mut().redo() {
            self.changed_all();
        }
    }
    fn can(&self) -> (bool, bool) {
        let e = self.ed.borrow();
        (e.can_undo(), e.can_redo())
    }
    fn zoom(&self, z: Zoom) {
        let z = match z {
            Zoom::In => Zoom::Percent(strip::step(self.percent(), true)),
            Zoom::Out => Zoom::Percent(strip::step(self.percent(), false)),
            z => z,
        };
        self.zoom_at(z, f64::from(self.canvas.width()) / 2.0, f64::from(self.canvas.height()) / 3.0);
    }
    fn folio(&self) -> Folio {
        let l = self.layout();
        let e = self.ed.borrow();
        let more = if l.done { "" } else { "+" };
        let words = if e.has_selection() {
            let n = documents_core::core_more::doc_word_count(&e.copy().iter().map(Para::text).collect::<Vec<_>>());
            tf!("{n} of {a} words", n = n, a = e.words())
        } else {
            let n = e.words();
            if n == 1 { t("1 word").into_owned() } else { tf!("{n} words", n = n) }
        };
        Folio { place: tf!("Page {a} of {b}{more}", a = self.page_now() + 1, b = l.pages.len(), more = more), count: words, zoom: self.percent() }
    }
    fn go(&self, place: &str) {
        let Ok(n) = place.trim().parse::<usize>() else { return };
        let l = self.layout();
        let n = n.clamp(1, l.pages.len()) - 1;
        let first = l.pages[n].items.iter().find_map(Item::para);
        if let Some(p) = first {
            let pos = l.frags(n).first().map(|f| Pos::new(f.at, f.lay.lines[f.first].start)).unwrap_or(self.ed.borrow().start_of(p));
            self.ed.borrow_mut().select(pos, pos);
        }
        self.sync();
        let y = self.strip.borrow().rect(n, 0.0).1;
        self.canvas.scroll_to(self.canvas.scroll().0, y - strip::GAP / 2.0);
        self.host.folio();
    }
    fn find(&self, q: &Query, step: i32) -> (usize, usize) {
        let rev = self.ed.borrow().revision();
        let now = Some((q.clone(), rev));
        if *self.hits_for.borrow() != now {
            self.hits.replace(self.ed.borrow().find(&q.text, q.case, q.whole));
            self.hits_for.replace(now);
        }
        let hits = self.hits.borrow().clone();
        self.canvas.queue_draw();
        if hits.is_empty() {
            return (0, 0);
        }
        let key = |p: &Pos| (p.at.para, p.at.cell, p.at.sub, p.off);
        let (a, b) = self.ed.borrow().range();
        let at = hits.iter().position(|h| *h == (a, b));
        let k = match (step, at) {
            (0, Some(k)) => k,
            (s, Some(k)) if s > 0 => (k + 1) % hits.len(),
            (_, Some(k)) => (k + hits.len() - 1) % hits.len(),
            (s, None) if s < 0 => hits.iter().rposition(|h| key(&h.1) <= key(&a)).unwrap_or(hits.len() - 1),
            _ => hits.iter().position(|h| key(&h.0) >= key(&a)).unwrap_or(0),
        };
        self.ed.borrow_mut().select(hits[k].0, hits[k].1);
        self.moved();
        (k + 1, hits.len())
    }
    fn can_replace(&self) -> bool {
        true
    }
    fn replace(&self, q: &Query, with: &str) {
        let now = self.ed.borrow().range();
        self.find(q, 0);
        if self.hits.borrow().contains(&now) {
            self.edit(|e| {
                e.select(now.0, now.1);
                if with.is_empty() {
                    e.delete_selection();
                } else {
                    e.insert(with, Kind::Other);
                }
            });
        }
        self.find(q, 0);
    }
    fn replace_all(&self, q: &Query, with: &str) -> usize {
        let n = self.edit(|e| e.replace_all(&q.text, with, q.case, q.whole));
        self.find(q, 0);
        n
    }
    fn pages(&self) -> Result<Box<dyn Pages>, String> {
        Ok(Box::new(DocPages::new(&self.ed.borrow().doc)))
    }
    fn macro_work(&self) -> Option<Work> {
        Some(Work::on_text(&self.ed.borrow()))
    }
    fn macro_done(&self, w: Work) {
        if let Work::Word(e) = w {
            self.ed.borrow_mut().one_step(|_| Some(*e));
            self.changed_all();
            self.reveal_caret();
        }
    }
    fn focus(&self) {
        self.canvas.grab_focus();
    }
    fn tap(&self, x: f64, y: f64) {
        self.press(1, x, y, false, false);
    }
    fn restyle(&self) {
        self.canvas.queue_draw();
    }
}
