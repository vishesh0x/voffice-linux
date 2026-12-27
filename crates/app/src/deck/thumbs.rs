//! The list of slides at the side.

use crate::i18n::t;
use super::DeckView;
use crate::brand;
use crate::canvas::Canvas;
use crate::strip::Tiles;
use crate::ui::{self, Later};
use documents_core::edit::deck::DeckEdit;
use gtk::prelude::*;
use gtk::{gdk, graphene};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use voffice_draw::ink::Ink;

const LEFT: f64 = 34.0;
const RIGHT: f64 = 14.0;
const GAP: f64 = 14.0;

pub struct Thumbs {
    pub root: gtk::Widget,
    canvas: Canvas,
    tiles: Rc<RefCell<Tiles>>,
    /// The stamps that the pictures show. They follow the real ones a moment later, so that typing stays quick.
    shown: Rc<RefCell<Vec<u64>>>,
    later: Later,
    /// While a slide is dragged: the place where it goes.
    drop: Rc<Cell<Option<usize>>>,
    last: Cell<usize>,
}

/// The height of one row for a list of this width, and of the picture in it.
fn row(v: &DeckView, w: f64) -> (f64, f64, f64) {
    let (pw, ph) = v.size();
    let tw = (w - LEFT - RIGHT).max(20.0);
    let th = (tw * ph / pw).round();
    (th + GAP, tw, th)
}

impl Thumbs {
    pub fn new(v: &Rc<DeckView>) -> Thumbs {
        let canvas = Canvas::new(gtk::AccessibleRole::List, "Slides");
        canvas.set_hexpand(false);
        let scroller = gtk::ScrolledWindow::builder().child(&canvas).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.add_css_class("desk");
        col.add_css_class("side-list");
        col.append(&scroller);
        let add = gtk::Button::builder().action_name("ed.slide-add").tooltip_text(&*t("New slide (Ctrl+M)")).margin_start(10).margin_end(10).margin_top(6).margin_bottom(8).child(&adw::ButtonContent::builder().icon_name("list-add-symbolic").label(&*t("New slide")).build()).build();
        add.add_css_class("flat");
        col.append(&add);
        let t = Thumbs { root: col.upcast(), canvas: canvas.clone(), tiles: Default::default(), shown: Rc::new(RefCell::new(v.stamps.borrow().clone())), later: Later::default(), drop: Default::default(), last: Cell::new(usize::MAX) };

        let (me, tiles, shown, drop) = (v.me.clone(), t.tiles.clone(), t.shown.clone(), t.drop.clone());
        let c = canvas.clone();
        canvas.on_draw(move |snap, w, h| {
            let Some(v) = me.upgrade() else { return };
            let e = v.ed.borrow();
            let (rh, tw, th) = row(&v, w);
            let (_, sy) = c.scroll();
            let scale = f64::from(c.scale_factor());
            let n = e.deck().slides.len();
            let r = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
            let red = brand::color(brand::RED);
            for i in (sy / rh).floor().max(0.0) as usize..n.min(((sy + h) / rh).ceil() as usize) {
                let y = (i as f64 * rh - sy + GAP / 2.0).round();
                let s = &e.deck().slides[i];
                if i == e.slide() {
                    snap.append_color(&brand::color(brand::RED_WASH), &r(4.0, y - GAP / 2.0 + 1.0, w - 8.0, rh - 2.0));
                    snap.append_color(&red, &r(LEFT - 3.0, y - 3.0, tw + 6.0, th + 6.0));
                } else {
                    snap.append_color(&brand::color(brand::RULE), &r(LEFT - 1.0, y - 1.0, tw + 2.0, th + 2.0));
                }
                let key = shown.borrow().get(i).copied().unwrap_or(0) << 1;
                tiles.borrow_mut().paint(snap, key, (LEFT, y, tw, th), tw / v.size().0, scale, (w, h), &|cr| voffice_draw::slide::slide(cr, e.deck(), s, v.size().0, v.size().1));
                if s.hidden {
                    snap.append_color(&brand::rgba(0x99FF_FFFF), &r(LEFT, y, tw, th));
                }
                let cr = snap.append_cairo(&r(0.0, y, LEFT, th));
                let l = voffice_draw::fonts::layout(&(i + 1).to_string(), &voffice_draw::fonts::desc(Some("Paper Mono"), 9.0, i == e.slide(), false));
                let ink = 0xFF00_0000 | brand::now(if i == e.slide() { brand::INK } else { brand::INK2 });
                cr.scale(1.333, 1.333);
                cr.color(ink);
                let lw = voffice_draw::fonts::size(&l).0;
                cr.text((LEFT - 8.0) / 1.333 - lw, y / 1.333 + 1.0, &l);
                if s.hidden {
                    cr.segment((LEFT - 9.0) / 1.333 - lw, y / 1.333 + 7.0, (LEFT - 6.0) / 1.333, y / 1.333 + 7.0, 1.0, ink);
                }
                if s.fx.is_some_and(|f| f.kind.id() != 0) || !s.anims.is_empty() {
                    let l = voffice_draw::fonts::layout("★", &voffice_draw::fonts::desc(None, 7.0, false, false));
                    cr.text((LEFT - 8.0) / 1.333 - voffice_draw::fonts::size(&l).0, y / 1.333 + 16.0, &l);
                }
            }
            if let Some(k) = drop.get() {
                let y = (k as f64 * rh - sy).round();
                snap.append_color(&red, &r(LEFT - 6.0, y - 1.5, tw + 12.0, 3.0));
            }
        });
        let me = v.me.clone();
        let c = canvas.clone();
        canvas.on_resize(move |w, _| {
            if let Some(v) = me.upgrade() {
                let n = v.ed.borrow().deck().slides.len() as f64;
                c.set_content(1.0, n * row(&v, w).0);
            }
        });

        let at = |v: &DeckView, c: &Canvas, y: f64| ((y + c.scroll().1) / row(v, f64::from(c.width())).0).max(0.0);
        let click = gtk::GestureClick::builder().button(0).build();
        let (me, c) = (v.me.clone(), canvas.clone());
        click.connect_pressed(move |g, n, x, y| {
            let Some(v) = me.upgrade() else { return };
            c.grab_focus();
            let i = at(&v, &c, y) as usize;
            if i >= v.ed.borrow().deck().slides.len() {
                return;
            }
            v.go_slide(i);
            if g.current_button() == gdk::BUTTON_SECONDARY {
                let mut items = vec![("New slide", "ed.slide-add"), ("Duplicate slide", "ed.slide-copy"), ("Delete slide", "ed.slide-delete"), ("", "")];
                items.extend(super::tools::SLIDE);
                ui::context_menu(&c, x, y, &ui::menu(&items));
            } else if n == 2 {
                v.canvas.grab_focus();
            }
        });
        canvas.add_controller(click);
        let drag = gtk::GestureDrag::new();
        let from = Rc::new(Cell::new(0usize));
        let (me, c, f) = (v.me.clone(), canvas.clone(), from.clone());
        drag.connect_drag_begin(move |_, _, y| {
            if let Some(v) = me.upgrade() {
                f.set(at(&v, &c, y) as usize);
            }
        });
        let (me, c, drop) = (v.me.clone(), canvas.clone(), t.drop.clone());
        drag.connect_drag_update(move |g, _, dy| {
            let (Some(v), Some((_, y))) = (me.upgrade(), g.start_point()) else { return };
            if dy.abs() > 8.0 || drop.get().is_some() {
                let n = v.ed.borrow().deck().slides.len();
                let h = f64::from(c.height());
                let y = y + dy;
                if y < 24.0 || y > h - 24.0 {
                    let (sx, sy) = c.scroll();
                    c.scroll_to(sx, sy + if y < 24.0 { -12.0 } else { 12.0 });
                }
                drop.set(Some((at(&v, &c, y).round() as usize).min(n)));
                c.queue_draw();
            }
        });
        let (me, c, drop) = (v.me.clone(), canvas.clone(), t.drop.clone());
        drag.connect_drag_end(move |_, _, _| {
            let Some(v) = me.upgrade() else { return };
            if let Some(k) = drop.take() {
                let i = from.get();
                let to = if k > i { k - 1 } else { k };
                if to != i {
                    v.edit(|e| e.move_slide(i, to));
                }
                c.queue_draw();
            }
        });
        canvas.add_controller(drag);

        let k = gtk::EventControllerKey::new();
        let me = v.me.clone();
        k.connect_key_pressed(move |_, key, _, m| {
            let Some(v) = me.upgrade() else { return false.into() };
            use gdk::Key as K;
            let shift = m.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK);
            let (i, n) = {
                let e = v.ed.borrow();
                (e.slide(), e.deck().slides.len())
            };
            match key {
                // Shift and an arrow moves the slide itself.
                K::Up if shift && i > 0 => v.edit(|e| e.move_slide(i, i - 1)),
                K::Down if shift && i + 1 < n => v.edit(|e| e.move_slide(i, i + 1)),
                K::Up | K::Left | K::Page_Up => v.go_slide(i.saturating_sub(1)),
                K::Down | K::Right | K::Page_Down => v.go_slide(i + 1),
                K::Home => v.go_slide(0),
                K::End => v.go_slide(n - 1),
                K::Delete | K::BackSpace => {
                    if !v.edit(DeckEdit::delete_slide) {
                        v.host.say("A presentation keeps one slide.");
                    }
                }
                K::Return | K::KP_Enter => _ = v.canvas.grab_focus(),
                _ => return false.into(),
            }
            true.into()
        });
        canvas.add_controller(k);
        t
    }

    pub fn sync(&self, v: &DeckView) {
        let (i, n) = {
            let e = v.ed.borrow();
            (e.slide(), e.deck().slides.len())
        };
        let w = f64::from(self.canvas.width()).max(100.0);
        let (rh, ..) = row(v, w);
        self.canvas.set_content(1.0, n as f64 * rh);
        if self.last.replace(i) != i && self.canvas.width() > 0 {
            self.canvas.reveal(0.0, i as f64 * rh, 10.0, rh, 4.0);
        }
        let now = v.stamps.borrow().clone();
        if self.shown.borrow().len() != now.len() {
            self.shown.replace(now);
            self.later.stop();
        } else if *self.shown.borrow() != now {
            let (shown, c) = (self.shown.clone(), self.canvas.clone());
            self.later.run(250, move || {
                shown.replace(now);
                c.queue_draw();
            });
        }
        self.canvas.queue_draw();
    }
}
