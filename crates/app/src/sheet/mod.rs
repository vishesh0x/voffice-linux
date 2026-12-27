//! The sheet view: the grid, the cell that is being typed, the formula bar, the tabs, the keyboard and the mouse.

mod commands;
mod dialogs;
mod filter;
mod tabs;
mod tools;
mod typing;

use crate::i18n::t;
use crate::tf;
use crate::brand;
use crate::canvas::{Canvas, Reader};
use crate::editor::{Editor, Folio, Host, Pressed, Query};
use crate::strip::{self, Zoom};
use crate::ui::{self, Later};
use documents_core::macros::cells::Functions;
use documents_core::macros::remote::Work;
use documents_core::edit::sheet::{Clip, Paste, Range, SheetEdit};
use documents_core::file::workbook::Workbook;
use documents_core::sheet_grid::{box_place, chart_box, picture_box, place_box, px_col, Grid, View, COLS, ROWS};
use documents_core::{numfmt, refs};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use voffice_draw::export::{Pages, SheetPages};
use voffice_draw::ink::Ink;
use voffice_draw::sheet::{self, Look, Painter};
use voffice_files::Content;

/// Colours for the references of a formula: the same in the text and around the cells.
pub const REF_INKS: [u32; 6] = [0xFF2B_5BA6, 0xFFB3_3C86, 0xFF2B_7148, 0xFF7A_4FB5, 0xFF9A_6A00, 0xFF0B_7A83];

/// A thing that floats over the cells.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Object {
    Picture(usize),
    Chart(usize),
}

/// What a press on the canvas started.
#[derive(Clone, Debug)]
enum Drag {
    None,
    Cells,
    Cols,
    Rows,
    /// (column, first width in pixels, first x)
    Width(u32, f64, f64),
    Height(u32, f64, f64),
    /// The block that a pull of the small square continues.
    Fill(Range, (u32, u32)),
    /// (picture, its first box, first point, whether the corner moves)
    Object(Object, (f64, f64, f64, f64), (f64, f64), bool),
    /// A reference in the formula that is typed.
    Point((u32, u32)),
}

pub struct SheetView {
    me: Weak<SheetView>,
    pub host: Rc<Host>,
    pub ed: RefCell<SheetEdit>,
    grid: RefCell<Rc<Grid>>,
    grid_for: Cell<(u64, usize)>,
    painter: RefCell<Painter>,
    pub canvas: Canvas,
    overlay: gtk::Overlay,
    root: gtk::Box,
    pub actions: gio::SimpleActionGroup,
    zoom: Cell<f64>,
    typing: typing::Typing,
    tools: RefCell<Option<tools::Tools>>,
    tabs: RefCell<Option<tabs::Tabs>>,
    drag: RefCell<Drag>,
    pointer: Cell<(f64, f64)>,
    pull: RefCell<Option<glib::SourceId>>,
    pub object: Cell<Option<Object>>,
    /// The column where the user started a row with Tab; Enter goes back to it.
    tab_from: Cell<Option<u32>>,
    hits: RefCell<Vec<(usize, u32, u32)>>,
    hits_for: RefCell<Option<(Query, u64)>>,
    /// Where each sheet was scrolled to.
    places: RefCell<HashMap<String, (f64, f64)>>,
    /// The cells of the last copy, which show a dashed line until the next change.
    copied: Cell<Option<(usize, Range, u64)>>,
    slow: Later,
}

thread_local! {
    static CLIP: RefCell<Option<Clip>> = const { RefCell::new(None) };
}

impl SheetView {
    pub fn new(wb: Workbook, host: Rc<Host>) -> Rc<SheetView> {
        let canvas = Canvas::new(gtk::AccessibleRole::TextBox, "Sheet");
        canvas.set_cursor_from_name(Some("cell"));
        let overlay = gtk::Overlay::builder().child(&canvas.scroller()).hexpand(true).vexpand(true).build();
        let mut ed = SheetEdit::new(wb);
        warm(&mut ed);
        let grid = sheet::grid(ed.sheet());
        let v = Rc::new_cyclic(|me| SheetView {
            me: me.clone(),
            host,
            grid_for: Cell::new((ed.revision(), ed.wb.current)),
            ed: RefCell::new(ed),
            grid: RefCell::new(Rc::new(grid)),
            painter: Default::default(),
            canvas,
            overlay,
            root: gtk::Box::new(gtk::Orientation::Vertical, 0),
            actions: gio::SimpleActionGroup::new(),
            zoom: Cell::new(1.0),
            typing: typing::Typing::new(),
            tools: RefCell::new(None),
            tabs: RefCell::new(None),
            drag: RefCell::new(Drag::None),
            pointer: Cell::new((0.0, 0.0)),
            pull: RefCell::new(None),
            object: Cell::new(None),
            tab_from: Cell::new(None),
            hits: Default::default(),
            hits_for: Default::default(),
            places: Default::default(),
            copied: Cell::new(None),
            slow: Later::default(),
        });
        v.connect();
        commands::add(&v);
        v.root.append(&typing::build(&v));
        v.root.append(&v.overlay);
        let tabs = tabs::Tabs::new();
        v.root.append(&tabs.root);
        v.tabs.replace(Some(tabs));
        v.tools.replace(Some(tools::Tools::new(&v)));
        v.set_extent();
        v.sync();
        v
    }

    // ---------------------------------------------------------------- the grid

    pub fn grid(&self) -> Rc<Grid> {
        self.grid.borrow().clone()
    }

    /// The part of the sheet that shows now.
    pub fn part(&self) -> View {
        let (x, y) = self.canvas.scroll();
        let z = self.zoom.get();
        View { x: x / z, y: y / z, w: f64::from(self.canvas.width()), h: f64::from(self.canvas.height()), zoom: z, headers: true }
    }

    /// The sheet is almost endless, so the scroll bar covers the used cells and a bit more, and grows on the way.
    fn set_extent(&self) {
        let e = self.ed.borrow();
        let (g, s, p) = (self.grid(), e.sheet(), self.part());
        let (hw, hh) = p.head();
        let z = p.zoom;
        let (cw, ch) = (p.w.max(400.0), p.h.max(300.0));
        let corner = if e.range().whole_cols() || e.range().whole_rows() { e.active } else { (e.active.0.max(e.corner.0), e.active.1.max(e.corner.1)) };
        let mut right = g.cols.pos(s.cols().max(corner.1 + 1).min(COLS));
        let mut down = g.rows.pos(s.rows().max(corner.0 + 1).min(ROWS));
        for k in 0..s.chart_count() {
            let b = chart_box(&g, s, k);
            right = right.max(b.0 + b.2);
            down = down.max(b.1 + b.3);
        }
        for q in &s.pictures {
            let b = picture_box(&g, q);
            right = right.max(b.0 + b.2);
            down = down.max(b.1 + b.3);
        }
        let w = (right.max(p.x + cw / z) + 0.6 * cw / z).min(g.cols.total()) * z + hw;
        let h = (down.max(p.y + ch / z) + 0.6 * ch / z).min(g.rows.total()) * z + hh;
        drop(e);
        self.canvas.set_content(w, h);
    }

    /// Makes the sizes of rows and columns again when the sheet changed.
    fn regrid(&self) {
        let e = self.ed.borrow();
        let now = (e.revision(), e.wb.current);
        if self.grid_for.replace(now) != now {
            self.grid.replace(Rc::new(sheet::grid(e.sheet())));
        }
    }

    pub fn reveal(&self, r: u32, c: u32) {
        let (g, p) = (self.grid(), self.part());
        if p.w < 10.0 {
            return;
        }
        self.set_extent();
        let (x, y) = p.reveal(&g, self.ed.borrow().sheet(), r, c);
        if (x - p.x).abs() > 0.01 || (y - p.y).abs() > 0.01 {
            self.canvas.scroll_to((x * p.zoom).ceil(), (y * p.zoom).ceil());
        }
    }

    // ---------------------------------------------------------------- changes

    /// Call after every change of the workbook.
    pub fn changed(&self) {
        warm(&mut self.ed.borrow_mut());
        self.painter.borrow_mut().changed();
        self.regrid();
        self.set_extent();
        self.sync();
        self.host.changed();
        self.canvas.update_contents(gtk::AccessibleTextContentChange::Insert, 0, 0);
    }

    /// Call after every move of the selection.
    pub fn moved(&self) {
        let at = self.ed.borrow().corner;
        self.reveal(at.0, at.1);
        self.sync();
        self.host.folio();
        self.say_cell();
    }

    /// Tells a screen reader the cell, after the last of quick moves.
    fn say_cell(&self) {
        self.slow.run(
            120,
            ui::weak(&self.me, |v| {
                if v.canvas.has_focus() {
                    v.canvas.announce(&v.cell_words(), gtk::AccessibleAnnouncementPriority::Medium);
                }
            }),
        );
    }

    fn cell_words(&self) -> String {
        let e = self.ed.borrow();
        let (r, c) = e.active;
        let shown = e.wb.shown(e.wb.current, r, c);
        let g = e.range();
        let mut words = if g.one() { refs::ref_name(r, c) } else { tf!("{a} to {b}", a = refs::ref_name(g.r1, g.c1), b = refs::ref_name(g.r2, g.c2)) };
        words.push_str(", ");
        words.push_str(&if shown.is_empty() { t("empty") } else { shown.as_str().into() });
        if e.sheet().raw(r, c).starts_with('=') {
            words.push_str(&format!(", {}", t("formula")));
        }
        if e.sheet().comments.contains_key(&(r, c)) {
            words.push_str(&format!(", {}", t("has a note")));
        }
        words
    }

    pub fn sync(&self) {
        if let Some(t) = &*self.tools.borrow() {
            t.sync(self);
        }
        if let Some(t) = &*self.tabs.borrow() {
            t.sync(self);
        }
        typing::sync(self);
        self.canvas.queue_draw();
    }

    /// Runs a step of the editor and shows the result.
    pub fn edit<T>(&self, f: impl FnOnce(&mut SheetEdit) -> T) -> Option<T> {
        self.commit();
        self.now(f)
    }

    /// The same, but it does not end the typing in a cell.
    fn now<T>(&self, f: impl FnOnce(&mut SheetEdit) -> T) -> Option<T> {
        {
            let e = self.ed.borrow();
            if e.locked(e.range()) {
                drop(e);
                self.host.say("This sheet is protected. Turn that off in the Sheet menu to change it.");
                return None;
            }
        }
        Some(self.force(f))
    }

    /// A change that a protected sheet lets through too (its tabs, its view, the protection).
    pub fn force<T>(&self, f: impl FnOnce(&mut SheetEdit) -> T) -> T {
        let (rev, at) = {
            let e = self.ed.borrow();
            (e.revision(), e.wb.current)
        };
        let out = f(&mut self.ed.borrow_mut());
        let e = self.ed.borrow();
        let (new, now) = (e.revision() != rev, e.wb.current != at);
        drop(e);
        if now {
            self.object.set(None);
        }
        if new {
            self.changed();
            let at = self.ed.borrow().active;
            self.reveal(at.0, at.1);
        } else {
            self.regrid();
            self.moved();
        }
        out
    }

    pub fn select(&self, a: (u32, u32), b: (u32, u32)) {
        self.object.set(None);
        self.ed.borrow_mut().select(a, b);
        self.moved();
    }

    /// Shows another sheet, at the place where the user left it.
    pub fn show_sheet(&self, i: usize) {
        {
            let mut e = self.ed.borrow_mut();
            if i >= e.wb.book.sheets.len() || i == e.wb.current {
                return;
            }
            self.places.borrow_mut().insert(e.sheet().name.clone(), self.canvas.scroll());
            e.wb.current = i;
            if !typing::formula_open(self) {
                e.active = (0, 0);
                e.corner = (0, 0);
            }
            warm(&mut e);
        }
        self.object.set(None);
        self.painter.borrow_mut().changed();
        self.regrid();
        self.set_extent();
        let at = self.places.borrow().get(&self.ed.borrow().sheet().name).copied().unwrap_or((0.0, 0.0));
        self.canvas.scroll_to(at.0, at.1);
        self.set_extent();
        self.sync();
        self.host.folio();
        let name = self.ed.borrow().sheet().name.clone();
        self.canvas.announce(&tf!("Sheet {name}", name = name), gtk::AccessibleAnnouncementPriority::Medium);
    }

    /// The next or previous sheet that is not hidden.
    pub fn next_sheet(&self, d: i32) {
        let to = {
            let e = self.ed.borrow();
            let l: Vec<usize> = e.wb.book.sheets.iter().enumerate().filter(|s| !s.1.hidden).map(|s| s.0).collect();
            let k = l.iter().position(|i| *i == e.wb.current).unwrap_or(0) as i32;
            l.get((k + d).clamp(0, l.len() as i32 - 1) as usize).copied()
        };
        if let Some(i) = to {
            self.show_sheet(i);
        }
    }

    // ---------------------------------------------------------------- drawing

    fn draw(&self, snap: &gtk::Snapshot, w: f64, h: f64) {
        let v = self.part();
        let g = self.grid();
        let cr = snap.append_cairo(&graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
        let accent = 0xFF00_0000 | brand::now(brand::RED);
        let c = |p| 0xFF00_0000 | brand::now(p);
        let look = Look { grid: 0xFFD9_D5CC, head: c(brand::PAPER), head_ink: c(brand::INK2), head_line: c(brand::RULE), frozen: c(brand::RULE_STRONG), paper: false };
        {
            // A formula that is too deep for this stack is calculated again on a bigger one.
            let i = self.ed.borrow().wb.current;
            let (a, b) = {
                let e = self.ed.borrow();
                (v.cell_at(&g, e.sheet(), 0.0, 0.0), v.cell_at(&g, e.sheet(), w, h))
            };
            self.ed.borrow_mut().wb.book.deep(|book| {
                for r in a.0..=b.0.min(a.0 + 400) {
                    for c in a.1..=b.1.min(a.1 + 200) {
                        book.value(i, r, c);
                    }
                }
            });
        }
        let e = self.ed.borrow();
        let s = e.sheet();
        let i = e.wb.current;
        self.painter.borrow_mut().paint(&cr, &e.wb.book, i, &g, &v, &look);
        let (hw, hh) = v.head();
        let z = v.zoom;
        let (fw, fh) = (g.cols.pos(s.freeze_cols) * z, g.rows.pos(s.freeze_rows) * z);
        // Draws something that belongs to cells, cut at the edge of the frozen part that it is not in.
        let over = |q: Range, f: &dyn Fn((f64, f64, f64, f64))| {
            let (x0, y0) = (if q.c1 < s.freeze_cols { hw } else { hw + fw }, if q.r1 < s.freeze_rows { hh } else { hh + fh });
            cr.saved(|cr| {
                cr.rectangle(x0, y0, w - x0, h - y0);
                cr.clip();
                let (x, y, bw, bh) = v.rect(&g, s, q.r1, q.c1, q.r2, q.c2);
                // Far edges stay near the window: Cairo has no room for very big numbers.
                let (a, b) = (x.max(-1000.0), (x + bw).min(w + 1000.0));
                let (t, u) = (y.max(-1000.0), (y + bh).min(h + 1000.0));
                f((a, t, (b - a).max(0.0), (u - t).max(0.0)));
            });
        };
        let faint = |c: u32, a: u32| (c & 0x00FF_FFFF) | (a << 24);

        // The arrows of a filter.
        if let Some(f) = &s.filter {
            for c in f.c1..=f.c2.min(f.c1 + 500) {
                if g.cols.size(c) < 14.0 {
                    continue;
                }
                let on = f.cols.iter().any(|x| x.0 == c) || f.color_cols.iter().any(|x| x.0 == c);
                over(Range::cell(f.row, c), &|b| {
                    let q = arrow_box(b, z);
                    if on {
                        cr.fill_rect(q.0, q.1, q.2, q.3, accent);
                    } else {
                        cr.fill_rect(q.0, q.1, q.2, q.3, 0xFFF7_F5F0);
                    }
                    cr.frame_rect(q.0 + 0.5, q.1 + 0.5, q.2 - 1.0, q.3 - 1.0, 1.0, if on { accent } else { 0xFF8C_877D });
                    triangle(&cr, q, if on { 0xFFFF_FFFF } else { 0xFF1A_1917 });
                });
            }
        }
        for (k, (_, r, c)) in self.hits.borrow().iter().filter(|x| x.0 == i).enumerate() {
            if k > 3000 {
                break;
            }
            let a = e.area(*r, *c);
            over(a, &|b| cr.fill_rect(b.0, b.1, b.2, b.3, 0x55FF_B089));
        }

        let typing = typing::at(self);
        let refs = typing::marks(self);
        for (q, ink) in &refs {
            over(*q, &|b| {
                cr.fill_rect(b.0, b.1, b.2, b.3, faint(*ink, 0x18));
                cr.frame_rect(b.0 + 1.0, b.1 + 1.0, (b.2 - 3.0).max(1.0), (b.3 - 3.0).max(1.0), 2.0, *ink);
            });
        }
        if typing.is_none_or(|t| t.0 == i) && refs.is_empty() {
            let q = e.range();
            let active = e.area(e.active.0, e.active.1);
            let focus = self.canvas.has_focus() || typing.is_some();
            if !q.one() && q != active {
                over(q, &|b| {
                    // The active cell stays white: that is where typed text goes.
                    let a = v.rect(&g, s, active.r1, active.c1, active.r2, active.c2);
                    cr.set_fill_rule(gtk::cairo::FillRule::EvenOdd);
                    cr.rectangle(b.0, b.1, b.2, b.3);
                    cr.rectangle(a.0, a.1, a.2, a.3);
                    cr.color(faint(accent, if focus { 0x24 } else { 0x16 }));
                    let _ = cr.fill();
                });
            }
            if self.object.get().is_none() && typing.is_none() {
                over(q, &|b| {
                    cr.frame_rect(b.0, b.1, (b.2 - 1.0).max(1.0), (b.3 - 1.0).max(1.0), 2.0, accent);
                    if !q.whole_cols() && !q.whole_rows() && !s.protected {
                        cr.fill_rect(b.0 + b.2 - 5.0, b.1 + b.3 - 5.0, 8.0, 8.0, 0xFFFF_FFFF);
                        cr.fill_rect(b.0 + b.2 - 4.0, b.1 + b.3 - 4.0, 6.0, 6.0, accent);
                    }
                });
                // A list rule puts an arrow beside its cell.
                if e.rule_at(e.active.0, e.active.1).is_some_and(|v| v.kind == 0) {
                    over(active, &|b| {
                        let q = arrow_box(b, z);
                        cr.fill_rect(q.0, q.1, q.2, q.3, accent);
                        triangle(&cr, q, 0xFFFF_FFFF);
                    });
                }
            }
        }
        if let Some((k, q, rev)) = self.copied.get() {
            if k == i && rev == e.revision() {
                over(q, &|b| {
                    cr.set_dash(&[5.0, 4.0], 0.0);
                    cr.frame_rect(b.0 + 1.0, b.1 + 1.0, (b.2 - 3.0).max(1.0), (b.3 - 3.0).max(1.0), 1.5, 0xFF1A_1917);
                });
            }
        }
        if let Drag::Fill(from, to) = &*self.drag.borrow() {
            let q = fill_block(*from, *to);
            over(q, &|b| {
                cr.set_dash(&[3.0, 3.0], 0.0);
                cr.frame_rect(b.0, b.1, b.2 - 1.0, b.3 - 1.0, 1.5, accent);
            });
        }
        if let Some(b) = self.object.get().and_then(|o| self.object_box(o, s, &g)) {
            let (x, y) = (hw + (b.0 - v.x) * z, hh + (b.1 - v.y) * z);
            let (bw, bh) = (b.2 * z, b.3 * z);
            cr.saved(|cr| {
                cr.rectangle(hw, hh, w, h);
                cr.clip();
                cr.frame_rect(x, y, bw, bh, 2.0, accent);
                cr.fill_rect(x + bw - 6.0, y + bh - 6.0, 12.0, 12.0, accent);
                cr.fill_rect(x + bw - 4.0, y + bh - 4.0, 8.0, 8.0, 0xFFFF_FFFF);
            });
        }
        let q = e.range();
        let col_mark = |c: u32| if !(q.c1..=q.c2).contains(&c) { 0 } else if q.whole_cols() { 2 } else { 1 };
        let row_mark = |r: u32| if !(q.r1..=q.r2).contains(&r) { 0 } else if q.whole_rows() { 2 } else { 1 };
        self.painter.borrow_mut().headers(&cr, s, &g, &v, &look, accent, &col_mark, &row_mark);
    }

    /// Puts a picture or a chart in another place, or gives it another size. `live`: moves with one number are one step to undo.
    fn put_object(&self, o: Object, b: (f64, f64, f64, f64), live: u32) {
        let to = box_place(&self.grid(), b);
        self.now(|e| match o {
            Object::Picture(k) => e.change_picture(k, live, |p| (p.row, p.col, p.dx, p.dy, p.cx, p.cy) = (to.row, to.col, to.dx, to.dy, to.cx, to.cy)),
            Object::Chart(k) => e.place_chart(k, live, to, |p| *p = to),
        });
    }

    fn object_box(&self, o: Object, s: &documents_core::Sheet, g: &Grid) -> Option<(f64, f64, f64, f64)> {
        match o {
            Object::Picture(k) => s.pictures.get(k).map(|p| picture_box(g, p)),
            Object::Chart(k) => (k < s.chart_count()).then(|| chart_box(g, s, k)),
        }
    }

    // ---------------------------------------------------------------- mouse

    /// The floating thing under a point of the window, and whether the point is on its corner.
    fn object_at(&self, x: f64, y: f64) -> Option<(Object, bool)> {
        let v = self.part();
        let (hw, hh) = v.head();
        if x < hw || y < hh {
            return None;
        }
        let e = self.ed.borrow();
        let (s, g) = (e.sheet(), self.grid());
        let (px, py) = ((x - hw) / v.zoom + v.x, (y - hh) / v.zoom + v.y);
        let near = 9.0 / v.zoom;
        let hit = |o: Object| {
            let b = self.object_box(o, s, &g)?;
            let corner = (px - b.0 - b.2).abs() < near && (py - b.1 - b.3).abs() < near && self.object.get() == Some(o);
            (corner || (px >= b.0 && px <= b.0 + b.2 && py >= b.1 && py <= b.1 + b.3)).then_some((o, corner))
        };
        (0..s.pictures.len()).rev().find_map(|k| hit(Object::Picture(k))).or_else(|| (0..s.chart_count()).rev().find_map(|k| hit(Object::Chart(k))))
    }

    /// The edge between two columns (or rows) in the headers, near a point: the one before the edge.
    fn edge_at(&self, x: f64, y: f64) -> Option<(bool, u32)> {
        let v = self.part();
        let (hw, hh) = v.head();
        let e = self.ed.borrow();
        let (s, g) = (e.sheet(), self.grid());
        if y < hh && x > hw {
            let c = v.cell_at(&g, s, x, y).1;
            let b = v.rect(&g, s, 0, c, 0, c);
            if (b.0 + b.2 - x).abs() < 5.0 {
                return Some((true, c));
            }
            return (x - b.0 < 5.0 && c > 0).then(|| (true, c - 1));
        }
        if x < hw && y > hh {
            let r = v.cell_at(&g, s, x, y).0;
            let b = v.rect(&g, s, r, 0, r, 0);
            if (b.1 + b.3 - y).abs() < 4.0 {
                return Some((false, r));
            }
            return (y - b.1 < 4.0 && r > 0).then(|| (false, r - 1));
        }
        None
    }

    /// Whether a point is on the small square at the corner of the selection.
    fn on_fill(&self, x: f64, y: f64) -> bool {
        let e = self.ed.borrow();
        let q = e.range();
        if q.whole_cols() || q.whole_rows() || self.object.get().is_some() || typing::at(self).is_some() || e.sheet().protected {
            return false;
        }
        let v = self.part();
        let (hw, hh) = v.head();
        let b = v.rect(&self.grid(), e.sheet(), q.r1, q.c1, q.r2, q.c2);
        x > hw && y > hh && (x - b.0 - b.2 + 1.0).abs() < 6.0 && (y - b.1 - b.3 + 1.0).abs() < 6.0
    }

    /// The arrow of a filter or a list under a point.
    fn arrow_at(&self, x: f64, y: f64) -> Option<Arrow> {
        let v = self.part();
        let (hw, hh) = v.head();
        if x < hw || y < hh {
            return None;
        }
        let e = self.ed.borrow();
        let (s, g) = (e.sheet(), self.grid());
        let (r, c) = v.cell_at(&g, s, x, y);
        let a = e.area(r, c);
        let b = v.rect(&g, s, a.r1, a.c1, a.r2, a.c2);
        let q = arrow_box(b, v.zoom);
        if x < q.0 || y < q.1 || x > q.0 + q.2 || y > q.1 + q.3 {
            return None;
        }
        if s.filter.as_ref().is_some_and(|f| f.row == r && (f.c1..=f.c2).contains(&c)) {
            return Some(Arrow::Filter(c));
        }
        ((a.r1, a.c1) == e.active && e.rule_at(r, c).is_some_and(|v| v.kind == 0)).then_some(Arrow::List)
    }

    fn cell_at(&self, x: f64, y: f64) -> (u32, u32) {
        self.part().cell_at(&self.grid(), self.ed.borrow().sheet(), x, y)
    }

    /// A button, a shape or a picture under a point that starts a macro.
    fn button_at(&self, x: f64, y: f64) -> Option<Pressed> {
        let v = self.part();
        let (hw, hh) = v.head();
        let e = self.ed.borrow();
        let (s, g) = (e.sheet(), self.grid());
        let (px, py) = ((x - hw) / v.zoom + v.x, (y - hh) / v.zoom + v.y);
        let on = |b: (f64, f64, f64, f64)| x > hw && y > hh && px >= b.0 && px <= b.0 + b.2 && py >= b.1 && py <= b.1 + b.3;
        let top = s.objects.iter().rev().find(|o| o.shows() && on(place_box(&g, &o.place)));
        let (press, name, text) = match top {
            Some(o) => {
                let words: Vec<&str> = o.shapes.iter().flat_map(|s| s.lines.iter().map(|l| l.text.trim())).filter(|t| !t.is_empty()).collect();
                (o.press.clone()?, o.own_name.clone(), words.join("\n"))
            }
            None => (s.pictures.iter().rev().find(|p| on(picture_box(&g, p)))?.file.as_ref()?.press()?.clone(), String::new(), String::new()),
        };
        Some(Pressed { press, module: s.code_name.clone(), name, text })
    }

    fn press(self: &Rc<Self>, n: i32, x: f64, y: f64, shift: bool, ctrl: bool) {
        let v = self.part();
        let (hw, hh) = v.head();
        // While a formula is typed, a click on a cell puts its reference into the formula.
        if x > hw && y > hh && typing::points(self) {
            let at = self.cell_at(x, y);
            typing::point(self, at, at);
            self.drag.replace(Drag::Point(at));
            return;
        }
        if !typing::end(self) {
            return;
        }
        self.canvas.grab_focus();
        self.tab_from.set(None);
        if let Some((col, i)) = self.edge_at(x, y) {
            let g = self.grid();
            if n >= 2 {
                self.edit(|e| if col { e.fit_width(i, &mut sheet::measure) } else { e.set_height(i, None, 0) });
            } else if col {
                self.drag.replace(Drag::Width(i, g.cols.size(i), x));
            } else {
                self.drag.replace(Drag::Height(i, g.rows.size(i), y));
            }
            return;
        }
        if self.on_fill(x, y) {
            let q = self.ed.borrow().range();
            if n >= 2 {
                self.fill_down();
            } else {
                self.drag.replace(Drag::Fill(q, (q.r2, q.c2)));
            }
            return;
        }
        if let Some(a) = self.arrow_at(x, y) {
            match a {
                Arrow::Filter(c) => filter::open(self, c),
                Arrow::List => dialogs::choices(self),
            }
            return;
        }
        // With Ctrl, a picture that starts a macro can be selected and moved.
        if n == 1 && !ctrl && self.host.press(|| self.button_at(x, y)) {
            return;
        }
        if let Some((o, corner)) = self.object_at(x, y) {
            self.object.set(Some(o));
            let b = self.object_box(o, self.ed.borrow().sheet(), &self.grid());
            if let Some(b) = b.filter(|_| !self.ed.borrow().sheet().protected) {
                self.drag.replace(Drag::Object(o, b, (x, y), corner));
            }
            if n >= 2 && matches!(o, Object::Chart(_)) {
                dialogs::chart_title(self);
            }
            self.sync();
            return;
        }
        let at = self.cell_at(x, y);
        let anchor = if shift { self.ed.borrow().active } else { at };
        if x < hw && y < hh {
            self.select((0, 0), (ROWS - 1, COLS - 1));
        } else if y < hh {
            self.drag.replace(Drag::Cols);
            self.quiet_select((0, anchor.1), (ROWS - 1, at.1));
        } else if x < hw {
            self.drag.replace(Drag::Rows);
            self.quiet_select((anchor.0, 0), (at.0, COLS - 1));
        } else {
            if n >= 2 {
                typing::begin(self, None, false);
                return;
            }
            if ctrl {
                let link = { let e = self.ed.borrow(); e.wb.shown(e.wb.current, at.0, at.1) };
                if link.starts_with("https://") || link.starts_with("http://") {
                    crate::window::open_link(self.host.window().as_ref(), &link);
                    return;
                }
            }
            self.drag.replace(Drag::Cells);
            self.select(anchor, at);
        }
    }

    /// Selects whole rows or columns without a jump of the window to their end.
    fn quiet_select(&self, a: (u32, u32), b: (u32, u32)) {
        self.object.set(None);
        self.ed.borrow_mut().select(a, b);
        self.sync();
        self.host.folio();
        self.say_cell();
    }

    fn drag_to(self: &Rc<Self>, x: f64, y: f64) {
        self.pointer.set((x, y));
        let v = self.part();
        let (hw, hh) = v.head();
        let at = self.cell_at(x.clamp(0.0, v.w - 1.0), y.clamp(0.0, v.h - 1.0));
        let drag = self.drag.borrow().clone();
        match drag {
            Drag::None => return,
            Drag::Cells => {
                let a = self.ed.borrow().active;
                if self.ed.borrow().corner != at {
                    self.ed.borrow_mut().select(a, at);
                    self.sync();
                    self.host.folio();
                }
            }
            Drag::Cols => {
                let a = self.ed.borrow().active;
                self.quiet_select((0, a.1), (ROWS - 1, at.1));
            }
            Drag::Rows => {
                let a = self.ed.borrow().active;
                self.quiet_select((a.0, 0), (at.0, COLS - 1));
            }
            Drag::Width(c, w, x0) => {
                let px = (w + (x - x0) / v.zoom).max(0.0);
                self.now(|e| if px < 3.0 { e.set_width(c, Some(0.0), 40 + c) } else { e.set_width(c, Some(px_col(e.sheet(), px)), 40 + c) });
                self.host.say(&tf!("Width {a} pixels", a = px.round()));
            }
            Drag::Height(r, h, y0) => {
                let px = (h + (y - y0) / v.zoom).max(0.0);
                self.now(|e| e.set_height(r, Some((px * 0.75) as f32), 100_000 + r));
                self.host.say(&tf!("Height {a} pixels", a = px.round()));
            }
            Drag::Fill(q, old) => {
                // The block grows down and to the side together. The square stands on the line between two cells, so the
                // pointer must go a little way into the next one: a hand does not move straight.
                let b = v.rect(&self.grid(), self.ed.borrow().sheet(), q.r1, q.c1, q.r2, q.c2);
                let calm = |p: f64, from: f64, long: f64, slack: f64| if p > from + long { (p - slack).max(from + long - 1.0) } else if p < from { (p + slack).min(from + 1.0) } else { p };
                let at = self.cell_at(calm(x, b.0, b.2, 16.0).clamp(0.0, v.w - 1.0), calm(y, b.1, b.3, 9.0).clamp(0.0, v.h - 1.0));
                let to = (if at.0 < q.r1 || at.0 > q.r2 { at.0 } else { q.r2 }, if at.1 < q.c1 || at.1 > q.c2 { at.1 } else { q.c2 });
                if to != old {
                    self.drag.replace(Drag::Fill(q, to));
                    self.canvas.queue_draw();
                }
            }
            Drag::Object(o, b, from, corner) => {
                let (dx, dy) = ((x - from.0) / v.zoom, (y - from.1) / v.zoom);
                if dx.abs() + dy.abs() < 2.0 {
                    return;
                }
                let new = match (o, corner) {
                    (_, false) => ((b.0 + dx).max(0.0), (b.1 + dy).max(0.0), b.2, b.3),
                    // A picture keeps its shape, a chart does not.
                    (Object::Picture(_), _) => {
                        let f = ((b.2 + dx) / b.2).max((b.3 + dy) / b.3).max(12.0 / b.2.min(b.3));
                        (b.0, b.1, b.2 * f, b.3 * f)
                    }
                    _ => (b.0, b.1, (b.2 + dx).max(80.0), (b.3 + dy).max(60.0)),
                };
                self.put_object(o, new, 7);
                return;
            }
            Drag::Point(a) => typing::point(self, a, at),
        }
        // Near an edge the sheet moves under the pointer.
        let out = x > v.w - 6.0 || y > v.h - 6.0 || (x < hw && v.x > 0.0) || (y < hh && v.y > 0.0);
        let sizes = matches!(drag, Drag::Width(..) | Drag::Height(..));
        if out && !sizes && self.pull.borrow().is_none() {
            let me = self.me.clone();
            let id = glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
                let Some(v) = me.upgrade() else { return glib::ControlFlow::Break };
                let (x, y) = v.pointer.get();
                let p = v.part();
                let (hw, hh) = p.head();
                let sideways = !matches!(*v.drag.borrow(), Drag::Rows);
                let upright = !matches!(*v.drag.borrow(), Drag::Cols);
                let pull = |p: f64, lo: f64, hi: f64| if p < lo { ((p - lo) * 0.6).clamp(-60.0, -8.0) } else if p > hi { ((p - hi) * 0.6).clamp(8.0, 60.0) } else { 0.0 };
                let d = (if sideways { pull(x, hw, p.w - 6.0) } else { 0.0 }, if upright { pull(y, hh, p.h - 6.0) } else { 0.0 });
                if d == (0.0, 0.0) || matches!(*v.drag.borrow(), Drag::None) {
                    v.pull.borrow_mut().take();
                    return glib::ControlFlow::Break;
                }
                let (sx, sy) = v.canvas.scroll();
                v.set_extent();
                v.canvas.scroll_to((sx + d.0).max(0.0), (sy + d.1).max(0.0));
                v.drag_to(x, y);
                glib::ControlFlow::Continue
            });
            self.pull.replace(Some(id));
        }
    }

    fn drag_end(&self) {
        if let Some(id) = self.pull.borrow_mut().take() {
            id.remove();
        }
        let d = self.drag.replace(Drag::None);
        if let Drag::Fill(q, to) = d {
            if to != (q.r2, q.c2) {
                self.edit(|e| e.fill_to(to));
            }
        }
        self.set_extent();
        self.canvas.queue_draw();
    }

    /// A double click on the small square: fills down as far as the column beside it goes.
    fn fill_down(&self) {
        let to = {
            let e = self.ed.borrow();
            let q = e.range();
            let s = e.sheet();
            let full = |c: u32| {
                let mut r = q.r2;
                while !s.raw(r + 1, c).is_empty() {
                    r += 1;
                }
                r
            };
            let left = if q.c1 > 0 { full(q.c1 - 1) } else { q.r2 };
            let last = if left > q.r2 { left } else { full(q.c2 + 1) };
            (last, q.c2, q.r2)
        };
        if to.0 > to.2 {
            self.edit(|e| e.fill_to((to.0, to.1)));
        }
    }

    // ---------------------------------------------------------------- keyboard

    fn go_step(&self, dr: i32, dc: i32, far: bool, keep: bool) {
        self.object.set(None);
        self.tab_from.set(None);
        {
            let mut e = self.ed.borrow_mut();
            let from = if keep { e.corner } else { e.active };
            let to = e.step(from, dr, dc, far);
            let a = if keep { e.active } else { to };
            e.select(a, to);
        }
        self.moved();
    }

    /// Goes to the next cell after an entry. In a block, it goes around in the block.
    pub fn after_entry(&self, dr: i32, dc: i32) {
        {
            let mut e = self.ed.borrow_mut();
            let g = e.range();
            if !g.one() && g != e.area(e.active.0, e.active.1) && !g.whole_cols() && !g.whole_rows() {
                let (mut r, mut c) = (i64::from(e.active.0) + i64::from(dr), i64::from(e.active.1) + i64::from(dc));
                let (r1, c1, r2, c2) = (i64::from(g.r1), i64::from(g.c1), i64::from(g.r2), i64::from(g.c2));
                if r > r2 { r = r1; c += 1; } else if r < r1 { r = r2; c -= 1; }
                if c > c2 { c = c1; if dc != 0 { r += 1; } } else if c < c1 { c = c2; if dc != 0 { r -= 1; } }
                if r > r2 { r = r1; } else if r < r1 { r = r2; }
                let far = |a: u32, b: u32, x: i64| if x as u32 == a { b } else { a };
                // The selection stays the same block; only the active cell in it moves.
                let at = (r as u32, c as u32);
                let _ = far;
                e.active = at;
                e.corner = (g.r1, g.c1);
                if Range::of(e.active, e.corner) != g {
                    // Only a corner can hold the block, so the block ends here.
                    e.corner = at;
                }
            } else {
                let from = e.active;
                let from = match (dr, self.tab_from.get()) {
                    (1, Some(c)) => (from.0, c),
                    _ => from,
                };
                if dc == 1 && self.tab_from.get().is_none() {
                    self.tab_from.set(Some(from.1));
                }
                if dr != 0 {
                    self.tab_from.set(None);
                }
                let to = e.step(from, dr, dc, false);
                e.select(to, to);
            }
        }
        self.moved();
    }

    fn key(self: &Rc<Self>, ctl: &gtk::EventControllerKey, key: gdk::Key, m: gdk::ModifierType) -> bool {
        let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
        let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
        if m.contains(gdk::ModifierType::ALT_MASK) {
            if matches!(key, gdk::Key::Down | gdk::Key::Up) {
                let (list, col) = {
                    let e = self.ed.borrow();
                    let (r, c) = e.active;
                    (e.rule_at(r, c).is_some_and(|v| v.kind == 0), e.sheet().filter.as_ref().is_some_and(|f| f.row == r && (f.c1..=f.c2).contains(&c)).then_some(c))
                };
                if let Some(c) = col {
                    filter::open(self, c);
                } else if list {
                    dialogs::choices(self);
                }
                return true;
            }
            return false;
        }
        use gdk::Key as K;
        let page = {
            let (g, v) = (self.grid(), self.part());
            let e = self.ed.borrow();
            let (hw, hh) = v.head();
            let a = v.cell_at(&g, e.sheet(), hw + 1.0, hh + g.rows.pos(e.sheet().freeze_rows) * v.zoom + 1.0);
            let b = v.cell_at(&g, e.sheet(), v.w - 1.0, v.h - 1.0);
            (b.0.saturating_sub(a.0)).max(1) as i32
        };
        if let Some(o) = self.object.get() {
            match key {
                K::Delete | K::KP_Delete | K::BackSpace => {
                    self.edit(|e| match o {
                        Object::Picture(k) => e.delete_picture(k),
                        Object::Chart(k) => e.delete_chart(k),
                    });
                    self.object.set(None);
                    self.sync();
                    return true;
                }
                K::Escape => {
                    self.object.set(None);
                    self.sync();
                    return true;
                }
                K::Left | K::Right | K::Up | K::Down => {
                    let d = if shift { 1.0 } else { 8.0 };
                    let b = self.object_box(o, self.ed.borrow().sheet(), &self.grid());
                    if let Some(b) = b.filter(|_| !self.ed.borrow().sheet().protected) {
                        let (x, y) = match key {
                            K::Left => (b.0 - d, b.1),
                            K::Right => (b.0 + d, b.1),
                            K::Up => (b.0, b.1 - d),
                            _ => (b.0, b.1 + d),
                        };
                        self.put_object(o, (x, y, b.2, b.3), 8);
                    }
                    return true;
                }
                _ => {}
            }
        }
        match key {
            K::Left | K::KP_Left => self.go_step(0, -1, ctrl, shift),
            K::Right | K::KP_Right => self.go_step(0, 1, ctrl, shift),
            K::Up | K::KP_Up => self.go_step(-1, 0, ctrl, shift),
            K::Down | K::KP_Down => self.go_step(1, 0, ctrl, shift),
            K::Page_Down | K::KP_Page_Down if ctrl => self.next_sheet(1),
            K::Page_Up | K::KP_Page_Up if ctrl => self.next_sheet(-1),
            K::Page_Down | K::KP_Page_Down | K::Page_Up | K::KP_Page_Up => {
                let d = if matches!(key, K::Page_Down | K::KP_Page_Down) { page } else { -page };
                let (sx, sy) = self.canvas.scroll();
                self.set_extent();
                self.canvas.scroll_to(sx, (sy + f64::from(d) * 20.0 * self.zoom.get()).max(0.0));
                let e = self.ed.borrow();
                let from = if shift { e.corner } else { e.active };
                let to = ((i64::from(from.0) + i64::from(d)).clamp(0, i64::from(ROWS) - 1) as u32, from.1);
                let a = if shift { e.active } else { to };
                drop(e);
                self.select(a, to);
            }
            K::Home | K::KP_Home => {
                let (a, to) = {
                    let e = self.ed.borrow();
                    let s = e.sheet();
                    let from = if shift { e.corner } else { e.active };
                    let to = if ctrl { (s.freeze_rows, s.freeze_cols) } else { (from.0, s.freeze_cols.min(from.1)) };
                    (if shift { e.active } else { to }, to)
                };
                self.select(a, to);
            }
            K::End | K::KP_End => {
                let (a, to) = {
                    let e = self.ed.borrow();
                    let s = e.sheet();
                    let from = if shift { e.corner } else { e.active };
                    let last = |r: u32| (0..s.cols()).rev().find(|c| !s.raw(r, *c).is_empty()).unwrap_or(0);
                    let to = if ctrl { (s.rows().max(1) - 1, s.cols().max(1) - 1) } else { (from.0, last(from.0)) };
                    (if shift { e.active } else { to }, to)
                };
                self.select(a, to);
            }
            K::Return | K::KP_Enter | K::ISO_Enter if !ctrl => self.after_entry(if shift { -1 } else { 1 }, 0),
            K::Tab | K::KP_Tab | K::ISO_Left_Tab if !ctrl => {
                self.after_entry(0, if shift || key == K::ISO_Left_Tab { -1 } else { 1 });
            }
            K::F2 => typing::begin(self, None, false),
            K::Delete | K::KP_Delete if !shift => {
                self.edit(SheetEdit::clear);
            }
            K::BackSpace => typing::begin(self, Some(""), true),
            K::Escape => {
                if self.copied.take().is_none() {
                    return false;
                }
                self.canvas.queue_draw();
            }
            K::Menu => {
                let b = {
                    let e = self.ed.borrow();
                    let a = e.active;
                    self.part().rect(&self.grid(), e.sheet(), a.0, a.1, a.0, a.1)
                };
                self.menu(b.0 + 8.0, b.1 + b.3);
            }
            _ => {
                // A letter starts an entry. The same key press goes on to the new text, so that input methods work too.
                let letter = key.to_unicode().is_some_and(|c| !c.is_control());
                let dead = key.name().is_some_and(|n| n.starts_with("dead_") || n == "Multi_key");
                if ctrl || m.contains(gdk::ModifierType::SUPER_MASK) || !(letter || dead) {
                    return false;
                }
                typing::begin(self, Some(""), true);
                if typing::at(self).is_some() {
                    ctl.forward(&self.typing.cell);
                }
            }
        }
        true
    }

    fn connect(self: &Rc<SheetView>) {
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
            }
        });
        let me = self.me.clone();
        c.on_zoom(move |f, x, y| {
            if let Some(v) = me.upgrade() {
                v.zoom_at((v.zoom.get() * f).clamp(0.25, 5.0), x, y);
            }
        });
        c.set_reader(self.clone());
        // The sheet grows when the user scrolls to its end.
        let me = self.me.clone();
        let grow = move |_: &gtk::Adjustment| {
            let me = me.clone();
            glib::idle_add_local_once(move || {
                if let Some(v) = me.upgrade() {
                    v.set_extent();
                    typing::place(&v);
                }
            });
        };
        let (g1, me) = (grow.clone(), self.me.clone());
        c.connect_vadjustment_notify(move |c| {
            if let Some(a) = c.vadjustment() {
                a.connect_value_changed(g1.clone());
            }
            let _ = &me;
        });
        c.connect_hadjustment_notify(move |c| {
            if let Some(a) = c.hadjustment() {
                a.connect_value_changed(grow.clone());
            }
        });
        if let Some(s) = self.overlay.child().and_downcast::<gtk::ScrolledWindow>() {
            for a in [s.hadjustment(), s.vadjustment()] {
                let me = self.me.clone();
                a.connect_value_changed(move |_| {
                    let me = me.clone();
                    glib::idle_add_local_once(move || {
                        if let Some(v) = me.upgrade() {
                            v.set_extent();
                            typing::place(&v);
                        }
                    });
                });
            }
        }

        let k = gtk::EventControllerKey::new();
        let me = self.me.clone();
        k.connect_key_pressed(move |ctl, key, _, m| me.upgrade().is_some_and(|v| v.key(ctl, key, m)).into());
        c.add_controller(k);
        let f = gtk::EventControllerFocus::new();
        f.connect_enter(ui_draw(&self.me));
        f.connect_leave(ui_draw(&self.me));
        c.add_controller(f);

        let click = gtk::GestureClick::builder().button(0).build();
        let me = self.me.clone();
        click.connect_pressed(move |g, n, x, y| {
            let Some(v) = me.upgrade() else { return };
            let m = g.current_event_state();
            match g.current_button() {
                1 => v.press(n, x, y, m.contains(gdk::ModifierType::SHIFT_MASK), m.contains(gdk::ModifierType::CONTROL_MASK)),
                3 => {
                    if !typing::end(&v) {
                        return;
                    }
                    let (hw, hh) = v.part().head();
                    let at = v.cell_at(x, y);
                    let q = v.ed.borrow().range();
                    let inside = if y < hh { q.whole_cols() && (q.c1..=q.c2).contains(&at.1) } else if x < hw { q.whole_rows() && (q.r1..=q.r2).contains(&at.0) } else { q.has(at.0, at.1) && v.object_at(x, y).is_none() };
                    if !inside {
                        v.press(1, x, y, false, false);
                        v.drag.replace(Drag::None);
                    }
                    v.canvas.grab_focus();
                    v.menu(x, y);
                }
                _ => {}
            }
        });
        let me = self.me.clone();
        click.connect_released(move |_, _, _, _| {
            if let Some(v) = me.upgrade() {
                v.drag_end();
            }
        });
        c.add_controller(click);
        let drag = gtk::GestureDrag::new();
        let me = self.me.clone();
        drag.connect_drag_update(move |g, dx, dy| {
            if let (Some(v), Some((x, y))) = (me.upgrade(), g.start_point()) {
                if dx.abs() + dy.abs() > 3.0 {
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
            let Some(v) = me.upgrade() else { return };
            let (hw, hh) = v.part().head();
            let name = match v.edge_at(x, y) {
                Some((true, _)) => "col-resize",
                Some((false, _)) => "row-resize",
                None if x < hw || y < hh || v.arrow_at(x, y).is_some() => "default",
                None if v.on_fill(x, y) => "crosshair",
                None if v.host.macros.get() && v.button_at(x, y).is_some() => "pointer",
                None => match v.object_at(x, y) {
                    Some((_, true)) => "nwse-resize",
                    Some(_) => "move",
                    None => "cell",
                },
            };
            v.canvas.set_cursor_from_name(Some(name));
            let tip = (x > hw && y > hh).then(|| v.cell_at(x, y)).and_then(|at| v.ed.borrow().sheet().comments.get(&at).cloned());
            v.canvas.set_tooltip_text(tip.as_deref());
        });
        c.add_controller(mv);
    }

    fn menu(&self, x: f64, y: f64) {
        let (hw, hh) = self.part().head();
        let mut items: Vec<(&str, &str)> = vec![];
        match self.object.get() {
            Some(Object::Picture(_)) => items.extend([("Replace picture…", "ed.picture-replace"), ("Save picture…", "ed.picture-save"), ("Delete picture", "ed.object-delete")]),
            Some(Object::Chart(k)) if k >= self.ed.borrow().sheet().charts.len() => items.push(("Delete chart", "ed.object-delete")),
            Some(Object::Chart(_)) => {
                items.extend(tools::CHARTS.map(|c| (c.0, c.2)));
                items.extend([("", ""), ("Title…", "ed.chart-title"), ("Use the selected cells", "ed.chart-cells"), ("Delete chart", "ed.object-delete")]);
            }
            None => {
                items.extend([("Cut", "ed.cut"), ("Copy", "ed.copy"), ("Paste", "ed.paste"), ("Paste values", "ed.paste-values"), ("Paste formats", "ed.paste-formats"), ("Paste turned", "ed.paste-turned"), ("", "")]);
                if y < hh || x >= hw {
                    items.extend([("Insert columns left", "ed.col-insert"), ("Delete columns", "ed.col-delete")]);
                }
                if y < hh {
                    items.extend([("Column width…", "ed.width"), ("Fit to text", "ed.fit-width"), ("Hide columns", "ed.cols-hide"), ("Show hidden columns", "ed.cols-show")]);
                }
                if x < hw || y >= hh {
                    items.extend([("", ""), ("Insert rows above", "ed.row-insert"), ("Delete rows", "ed.row-delete")]);
                }
                if x < hw {
                    items.extend([("Row height…", "ed.height"), ("Fit to text", "ed.fit-height"), ("Hide rows", "ed.rows-hide"), ("Show hidden rows", "ed.rows-show")]);
                }
                items.extend([("", ""), ("Clear contents", "ed.clear"), ("Clear formatting", "ed.clear-formats"), ("", ""), ("Sort A to Z", "ed.sort-up"), ("Sort Z to A", "ed.sort-down"), ("Add comment…", "ed.note")]);
            }
        }
        ui::context_menu(&self.canvas, x, y, &ui::menu(&items));
    }

    fn zoom_at(&self, z: f64, x: f64, y: f64) {
        let old = self.part();
        let (hw, hh) = old.head();
        self.zoom.set(z);
        self.set_extent();
        let new = self.part().head();
        // The same place of the sheet stays under the pointer.
        let at = (old.x + (x - hw).max(0.0) / old.zoom, old.y + (y - hh).max(0.0) / old.zoom);
        self.canvas.scroll_to(((at.0 * z) - (x - new.0).max(0.0)).max(0.0), ((at.1 * z) - (y - new.1).max(0.0)).max(0.0));
        typing::place(self);
        self.canvas.queue_draw();
        self.host.folio();
    }

    // ---------------------------------------------------------------- clipboard

    fn copy(&self, cut: bool) {
        let clip = {
            let e = self.ed.borrow();
            if cut && e.locked(e.range()) {
                self.host.say("This sheet is protected.");
                return;
            }
            self.copied.set(Some((e.wb.current, e.used(), e.revision())));
            e.copy(cut)
        };
        let mut provide = vec![gdk::ContentProvider::for_value(&clip.text.to_value())];
        if let Some(html) = clip.html() {
            provide.push(gdk::ContentProvider::for_bytes("text/html", &glib::Bytes::from_owned(html.into_bytes())));
        }
        let _ = self.canvas.clipboard().set_content(Some(&gdk::ContentProvider::new_union(&provide)));
        CLIP.with(|c| c.replace(Some(clip)));
        self.canvas.queue_draw();
    }

    fn paste(&self, how: Paste) {
        let Some(me) = self.me.upgrade() else { return };
        let clip = self.canvas.clipboard();
        glib::spawn_future_local(async move {
            let f = clip.formats();
            if f.contains_type(glib::Type::STRING) {
                let Ok(Some(t)) = clip.read_text_future().await else { return };
                let own = CLIP.with(|c| c.borrow().clone()).filter(|_| clip.is_local());
                me.edit(|e| e.paste(&t, own.as_ref(), how));
            } else if f.contains_type(gdk::Texture::static_type()) {
                if let Ok(Some(t)) = clip.read_texture_future().await {
                    me.insert_picture(t.save_to_png_bytes().to_vec());
                }
            }
        });
    }

    pub fn insert_picture(&self, bytes: Vec<u8>) {
        let made = ui::office_picture(bytes).and_then(|b| {
            let (w, h) = documents_core::office_logic::picture_size(&b)?;
            let ext = if b.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
            Some((b, w, h, ext))
        });
        match made {
            Some((b, w, h, ext)) => {
                self.edit(|e| e.add_picture(b, ext, w, h));
            }
            None => self.host.say("Voffice cannot read this picture."),
        }
    }

    /// The number of the totals in the bar at the bottom.
    fn totals(&self) -> String {
        let e = self.ed.borrow();
        if e.range().one() {
            return String::new();
        }
        let (full, n, sum, lo, hi) = e.totals();
        if full == 0 {
            return String::new();
        }
        if n == 0 {
            return tf!("Count {full}", full = full);
        }
        let f = |v: f64| {
            // As the cells show them: money stays money.
            let k = e.sheet().fmt_of(e.active.0, e.active.1).num;
            if matches!(k, 1 | 3 | 4 | 6 | 7 | 14 | 15) { numfmt::fmt_num(v, i32::from(k)) } else { numfmt::fmt((v * 1e9).round() / 1e9) }
        };
        tf!("Sum {a}   Average {b}   Min {c}   Max {d}   Count {full}", a = f(sum), b = f(sum / n as f64), c = f(lo), d = f(hi), full = full)
    }
}

enum Arrow {
    Filter(u32),
    List,
}

/// The box of the arrow in a cell's right corner.
fn arrow_box(b: (f64, f64, f64, f64), z: f64) -> (f64, f64, f64, f64) {
    let s = (15.0 * z).clamp(12.0, 26.0).min(b.3 - 2.0).round();
    ((b.0 + b.2 - s - 2.0).round(), (b.1 + b.3 - s - 2.0).round(), s, s)
}

fn triangle(cr: &gtk::cairo::Context, q: (f64, f64, f64, f64), ink: u32) {
    let (x, y, k) = (q.0 + q.2 / 2.0, q.1 + q.3 / 2.0, q.2 / 4.0);
    cr.color(ink);
    cr.move_to(x - k, y - k / 2.0);
    cr.line_to(x + k, y - k / 2.0);
    cr.line_to(x, y + k * 0.7);
    cr.close_path();
    let _ = cr.fill();
}

fn fill_block(q: Range, to: (u32, u32)) -> Range {
    Range { r1: q.r1.min(to.0), c1: q.c1.min(to.1), r2: q.r2.max(to.0), c2: q.c2.max(to.1) }
}

fn ui_draw(me: &Weak<SheetView>) -> impl Fn(&gtk::EventControllerFocus) + 'static {
    let f = ui::weak(me, |v| v.canvas.queue_draw());
    move |_| f()
}

/// Calculates the formulas of the current sheet ahead, on a bigger stack when one needs it. Very big sheets calculate
/// what shows only.
fn warm(e: &mut SheetEdit) {
    let i = e.wb.current;
    let l: Vec<(u32, u32)> = e.sheet().entries().into_iter().filter(|x| x.2.starts_with('=')).map(|x| (x.0, x.1)).take(20_001).collect();
    if !l.is_empty() && l.len() <= 20_000 {
        e.wb.book.deep(|b| l.iter().for_each(|(r, c)| _ = b.value(i, *r, *c)));
    }
}

impl Reader for SheetView {
    fn text(&self) -> String {
        self.cell_words()
    }
    fn caret(&self) -> u32 {
        0
    }
    fn selection(&self) -> Option<(u32, u32)> {
        None
    }
}

impl Editor for SheetView {
    fn view(&self) -> gtk::Widget {
        self.root.clone().upcast()
    }
    fn tools(&self) -> Option<gtk::Widget> {
        self.tools.borrow().as_ref().map(|t| t.root.clone())
    }
    fn side(&self) -> Option<gtk::Widget> {
        None
    }
    fn actions(&self) -> gio::SimpleActionGroup {
        self.actions.clone()
    }
    fn commit(&self) {
        typing::keep(self);
    }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) {
        let mut e = self.ed.borrow_mut();
        let wb = std::mem::replace(&mut e.wb, Workbook::from_sheets(Vec::new()));
        let mut c = Content::Sheet(wb);
        f(&mut c);
        if let Content::Sheet(wb) = c {
            e.wb = wb;
        }
    }
    fn revision(&self) -> u64 {
        self.ed.borrow().revision()
    }
    fn undo(&self) {
        typing::keep(self);
        self.object.set(None);
        self.force(SheetEdit::undo);
    }
    fn redo(&self) {
        typing::keep(self);
        self.object.set(None);
        self.force(SheetEdit::redo);
    }
    fn can(&self) -> (bool, bool) {
        let e = self.ed.borrow();
        (e.can_undo(), e.can_redo())
    }
    fn zoom(&self, z: Zoom) {
        let now = self.zoom.get() * 100.0;
        let p = match z {
            Zoom::In => strip::step(now, true),
            Zoom::Out => strip::step(now, false),
            Zoom::Percent(p) => p,
            Zoom::Width => {
                // All used columns in the window.
                let e = self.ed.borrow();
                let w = self.grid().cols.pos(e.sheet().cols().max(1));
                ((f64::from(self.canvas.width()) - 60.0) / w * 100.0).clamp(25.0, 200.0)
            }
            Zoom::Page => {
                let e = self.ed.borrow();
                let g = self.grid();
                let (w, h) = (g.cols.pos(e.sheet().cols().max(1)), g.rows.pos(e.sheet().rows().max(1)));
                ((f64::from(self.canvas.width()) - 60.0) / w).min((f64::from(self.canvas.height()) - 40.0) / h).clamp(0.25, 2.0) * 100.0
            }
        };
        self.zoom_at((p / 100.0).clamp(0.25, 5.0), 0.0, 0.0);
    }
    fn folio(&self) -> Folio {
        let e = self.ed.borrow();
        let g = e.range();
        let place = if g.one() || g.whole_cols() || g.whole_rows() { g.name() } else { format!("{} · {} × {}", g.name(), g.r2 - g.r1 + 1, g.c2 - g.c1 + 1) };
        drop(e);
        Folio { place, count: self.totals(), zoom: self.zoom.get() * 100.0 }
    }
    fn go(&self, place: &str) {
        self.commit();
        let to = {
            let e = self.ed.borrow();
            let names = &e.sheet().names;
            let (k, v): (Vec<String>, Vec<String>) = names.iter().cloned().unzip();
            documents_core::core_more::resolve_go_to(place.trim(), &k, &v)
        };
        let Some(t) = to else {
            self.host.say(&tf!("“{a}” is not a cell or a name.", a = place.trim()));
            return;
        };
        dialogs::go_to(self, &t);
        self.canvas.grab_focus();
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
            (e.wb.current, e.active.0, e.active.1)
        };
        let at = hits.iter().position(|h| *h == me);
        let k = match (step, at) {
            (0, Some(k)) => k,
            (s, Some(k)) if s > 0 => (k + 1) % hits.len(),
            (_, Some(k)) => (k + hits.len() - 1) % hits.len(),
            (s, None) if s < 0 => hits.iter().rposition(|h| *h <= me).unwrap_or(hits.len() - 1),
            _ => hits.iter().position(|h| *h >= me).unwrap_or(0),
        };
        let (i, r, c) = hits[k];
        self.show_sheet(i);
        self.select((r, c), (r, c));
        (k + 1, hits.len())
    }
    fn can_replace(&self) -> bool {
        true
    }
    fn replace(&self, q: &Query, with: &str) {
        self.find(q, 0);
        let (i, a) = {
            let e = self.ed.borrow();
            (e.wb.current, e.active)
        };
        if self.hits.borrow().contains(&(i, a.0, a.1)) {
            self.edit(|e| e.replace(&[a], &q.text, with, q.case, q.whole));
        }
        self.find(q, 1);
    }
    fn replace_all(&self, q: &Query, with: &str) -> usize {
        self.commit();
        let hits = self.ed.borrow().find(&q.text, q.case, q.whole);
        let home = self.ed.borrow().wb.current;
        let sheets: std::collections::BTreeSet<usize> = hits.iter().map(|h| h.0).collect();
        let n = self.force(|e| {
            let run = |e: &mut SheetEdit| {
                let mut n = 0;
                for i in &sheets {
                    if e.wb.book.sheets[*i].protected {
                        continue;
                    }
                    e.wb.current = *i;
                    let l: Vec<(u32, u32)> = hits.iter().filter(|h| h.0 == *i).map(|h| (h.1, h.2)).collect();
                    n += e.replace(&l, &q.text, with, q.case, q.whole);
                }
                e.wb.current = home;
                n
            };
            // One step back undoes all sheets together.
            if sheets.len() > 1 { e.book(0, run) } else { run(e) }
        });
        self.find(q, 0);
        n
    }
    fn pages(&self) -> Result<Box<dyn Pages>, String> {
        self.commit();
        let e = self.ed.borrow();
        let l: Vec<usize> = e.wb.book.sheets.iter().enumerate().filter(|s| !s.1.hidden).map(|s| s.0).collect();
        let mut p = SheetPages::new(e.wb.book.clone(), &l);
        if p.count() == 0 {
            p = SheetPages::new(e.wb.book.clone(), &[e.wb.current]);
        }
        if p.count() == 0 {
            return Err("All sheets are empty, so there is nothing to print.".into());
        }
        Ok(Box::new(p))
    }
    fn macro_work(&self) -> Option<Work> {
        Some(Work::on_sheet(&self.ed.borrow()))
    }
    fn macro_done(&self, w: Work) {
        if let Work::Sheet(e) = w {
            self.object.set(None);
            self.force(|o| {
                if e.can_undo() {
                    o.one_step(|_| Some(*e));
                } else {
                    // The macro only read, or only went to other cells.
                    (o.wb.current, o.active, o.corner) = (e.wb.current, e.active, e.corner);
                }
            });
        }
    }
    fn own_functions(&self, f: Option<Functions>) {
        self.ed.borrow_mut().wb.use_functions(f);
        self.canvas.queue_draw();
    }
    fn focus(&self) {
        self.canvas.grab_focus();
    }
    fn tap(&self, x: f64, y: f64) {
        if let Some(v) = self.me.upgrade() {
            v.press(1, x, y, false, false);
            v.drag_end();
        }
    }
    fn restyle(&self) {
        self.canvas.queue_draw();
    }
}
