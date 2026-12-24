//! The slide show: one slide on the whole screen, with transitions and animations.

use super::DeckView;
use crate::canvas::Canvas;
use crate::{strip, ui};
use documents_core::slides::fx::{self, Layer, Timeline, TransitionKind};
use documents_core::slides::model::Deck;
use gtk::prelude::*;
use gtk::{gdk, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::time::Instant;
use voffice_draw::ink::Ink;
use voffice_draw::slide as paint;

struct Show {
    me: Weak<Show>,
    deck: Deck,
    view: Weak<DeckView>,
    win: gtk::Window,
    canvas: Canvas,
    slide: Cell<usize>,
    /// How many clicks of this slide's animations are done, and when the last one was.
    click: Cell<u32>,
    since: Cell<Instant>,
    line: RefCell<Timeline>,
    /// The slide before, while the change goes on.
    from: RefCell<Option<(gdk::Texture, Instant)>>,
    still: RefCell<Option<((usize, u32, i32, i32), gdk::Texture)>>,
    /// 1 black, 2 white, 3 the page at the end.
    cover: Cell<u8>,
    typed: RefCell<String>,
    ticking: Cell<bool>,
    pointer: ui::Later,
    next: ui::Later,
}

pub fn start(v: &Rc<DeckView>, from: usize) {
    v.edit(|e| e.stop_text());
    let deck = v.ed.borrow().deck().clone();
    // A show starts at a slide that is not hidden; if all are hidden, it shows them all.
    let mut deck = deck;
    if deck.slides.iter().all(|s| s.hidden) {
        deck.slides.iter_mut().for_each(|s| s.hidden = false);
    }
    let i = (from..deck.slides.len()).chain(0..from).find(|i| !deck.slides[*i].hidden).unwrap_or(0);
    let win = gtk::Window::builder().title("Slide show").decorated(false).default_width(1280).default_height(720).build();
    win.set_transient_for(v.host.window().as_ref());
    win.set_application(v.host.window().and_then(|w| w.application()).as_ref());
    win.add_css_class("show");
    let canvas = Canvas::new(gtk::AccessibleRole::Img, "Slide show");
    canvas.add_css_class("show");
    win.set_child(Some(&canvas));
    let s = Rc::new_cyclic(|me| Show {
        me: me.clone(),
        deck,
        view: Rc::downgrade(v),
        win: win.clone(),
        canvas,
        slide: Cell::new(i),
        click: Cell::new(0),
        since: Cell::new(Instant::now()),
        line: RefCell::new(Timeline::new(&[], &[])),
        from: RefCell::new(None),
        still: RefCell::new(None),
        cover: Cell::new(0),
        typed: Default::default(),
        ticking: Cell::new(false),
        pointer: Default::default(),
        next: Default::default(),
    });
    s.connect();
    s.enter(i, false);
    win.fullscreen();
    win.present();
    s.canvas.grab_focus();
    // The window keeps the show.
    let keep = RefCell::new(Some(s));
    win.connect_destroy(move |_| {
        keep.take();
    });
}

impl Show {
    fn timeline(&self, i: usize) -> Timeline {
        let s = &self.deck.slides[i];
        let keys: Vec<u32> = s.shapes.iter().filter_map(|s| s.key).map(|k| k as u32).collect();
        Timeline::new(&s.anims, &keys)
    }

    /// Shows a slide. `done`: all of its animations have happened, as when the user goes back to it.
    fn enter(&self, i: usize, done: bool) {
        self.slide.set(i);
        let t = self.timeline(i);
        self.click.set(if done { t.clicks() } else { 0 });
        let quiet = done;
        self.line.replace(t);
        self.since.set(if quiet { Instant::now() - std::time::Duration::from_secs(3600) } else { Instant::now() });
        self.still.replace(None);
        self.plan();
        self.tick();
        let words: Vec<String> = self.deck.slides[i].shapes.iter().map(documents_core::edit::deck::shape_words).filter(|t| !t.is_empty()).collect();
        self.canvas.update_property(&[gtk::accessible::Property::Label(&format!("Slide {}. {}", i + 1, words.join(". ")))]);
        self.canvas.announce(&words.join(". "), gtk::AccessibleAnnouncementPriority::Medium);
    }

    /// Slides that go on by themselves.
    fn plan(&self) {
        self.next.stop();
        let fx = self.deck.slides[self.slide.get()].fx;
        if let Some(ms) = fx.and_then(|f| f.advance_after_ms) {
            let all: u32 = (0..=self.line.borrow().clicks()).map(|c| self.line.borrow().click_duration_ms(c)).sum();
            self.next.run(u64::from(ms.max(all)) + u64::from(fx.map_or(0, |f| f.duration_or_default())), ui::weak(&self.me, |s| s.change(1, true)));
        }
    }

    fn neighbour(&self, d: i32) -> Option<usize> {
        let mut i = self.slide.get() as i32;
        loop {
            i += d;
            let s = self.deck.slides.get(usize::try_from(i).ok()?)?;
            if !s.hidden {
                return Some(i as usize);
            }
        }
    }

    /// To the next slide or the one before, with its transition when it goes forward.
    fn change(&self, d: i32, moving: bool) {
        let Some(to) = self.neighbour(d) else {
            if d > 0 {
                self.cover.set(3);
                self.from.replace(None);
                self.canvas.queue_draw();
            }
            return;
        };
        self.jump(to, moving && d > 0, d < 0);
    }

    fn jump(&self, to: usize, moving: bool, done: bool) {
        let fx = self.deck.slides[to].fx.unwrap_or_default();
        let old = if moving && !matches!(fx.kind, TransitionKind::None | TransitionKind::Cut) && fx.duration_or_default() > 0 { self.picture(self.slide.get(), self.click.get(), u32::MAX) } else { None };
        self.from.replace(old.map(|t| (t, Instant::now())));
        self.enter(to, done);
    }

    fn forward(&self) {
        if self.cover.get() == 3 {
            self.win.close();
            return;
        }
        if self.cover.take() != 0 {
            self.canvas.queue_draw();
            return;
        }
        if self.from.take().is_some() {
            // A click while a slide comes in shows it at once.
            self.canvas.queue_draw();
            return;
        }
        if self.click.get() < self.line.borrow().clicks() {
            self.click.set(self.click.get() + 1);
            self.since.set(Instant::now());
            self.still.replace(None);
            self.tick();
            return;
        }
        self.change(1, true);
    }

    fn back(&self) {
        if self.cover.take() != 0 {
            self.canvas.queue_draw();
            return;
        }
        self.from.replace(None);
        if self.click.get() > 0 {
            self.click.set(self.click.get() - 1);
            self.since.set(Instant::now() - std::time::Duration::from_secs(3600));
            self.still.replace(None);
            self.canvas.queue_draw();
        } else {
            self.change(-1, false);
        }
    }

    // ---------------------------------------------------------------- drawing

    /// The slide's box on the screen.
    fn place(&self) -> (f64, f64, f64, f64) {
        let (vw, vh) = (f64::from(self.canvas.width()), f64::from(self.canvas.height()));
        let (w, h) = (f64::from(self.deck.w_pt.max(1.0)), f64::from(self.deck.h_pt.max(1.0)));
        let k = (vw / w).min(vh / h);
        (((vw - w * k) / 2.0).floor(), ((vh - h * k) / 2.0).floor(), (w * k).round(), (h * k).round())
    }

    fn picture(&self, i: usize, click: u32, t: u32) -> Option<gdk::Texture> {
        let p = self.place();
        let sf = f64::from(self.canvas.scale_factor());
        let s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, ((p.2 * sf) as i32).max(1), ((p.3 * sf) as i32).max(1)).ok()?;
        {
            let cr = gtk::cairo::Context::new(&s).ok()?;
            cr.scale(sf, sf);
            self.paint(&cr, i, click, t, p.2, p.3);
        }
        strip::texture(s)
    }

    fn paint(&self, cr: &gtk::cairo::Context, i: usize, click: u32, t: u32, w: f64, h: f64) {
        let s = &self.deck.slides[i];
        paint::background(cr, s, w, h);
        let own;
        let line = if i == self.slide.get() { &*self.line.borrow() } else { own = self.timeline(i); &own };
        let states = line.state_at(click, t);
        for sh in &s.shapes {
            let st = sh.key.and_then(|k| states.iter().find(|x| x.key == k as u32));
            let Some(st) = st else {
                paint::shape(cr, &self.deck, s, sh, w, h);
                continue;
            };
            if !st.visible || st.opacity <= 0.001 {
                continue;
            }
            cr.saved(|cr| {
                cr.translate(f64::from(st.dx) * w, f64::from(st.dy) * h);
                if st.scale != 1.0 || st.rotation_deg != 0.0 {
                    let (cx, cy) = (f64::from(sh.x + sh.w / 2.0) * w, f64::from(sh.y + sh.h / 2.0) * h);
                    cr.translate(cx, cy);
                    cr.rotate(f64::from(st.rotation_deg).to_radians());
                    let k = f64::from(st.scale).max(0.001);
                    cr.scale(k, k);
                    cr.translate(-cx, -cy);
                }
                if st.opacity < 0.999 {
                    cr.push_group();
                    paint::shape(cr, &self.deck, s, sh, w, h);
                    if cr.pop_group_to_source().is_ok() {
                        let _ = cr.paint_with_alpha(f64::from(st.opacity));
                    }
                } else {
                    paint::shape(cr, &self.deck, s, sh, w, h);
                }
            });
        }
    }

    fn draw(&self, snap: &gtk::Snapshot, w: f64, h: f64) {
        let r = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        let whole = r(0.0, 0.0, w, h);
        snap.append_color(&gdk::RGBA::BLACK, &whole);
        match self.cover.get() {
            2 => return snap.append_color(&gdk::RGBA::WHITE, &whole),
            1 => return,
            3 => {
                let cr = snap.append_cairo(&whole);
                let l = voffice_draw::fonts::layout("The end. Click or press Escape to leave.", &voffice_draw::fonts::desc(Some("Paper Mono"), 14.0, false, false));
                let (tw, _) = voffice_draw::fonts::size(&l);
                cr.color(0xFFB3_AEA4);
                cr.text((w - tw) / 2.0, 28.0, &l);
                return;
            }
            _ => {}
        }
        let p = self.place();
        let ms = self.since.get().elapsed().as_millis().min(3_600_000) as u32;
        let from = self.from.borrow().clone();
        let fx = self.deck.slides[self.slide.get()].fx.unwrap_or_default();
        let part = from.as_ref().map(|f| f.1.elapsed().as_millis() as f32 / fx.duration_or_default().max(1) as f32);
        let whole_slide = r(p.0, p.1, p.2, p.3);
        let now = if part.is_some_and(|x| x < 1.0) { 0 } else { ms };
        let running = now < self.line.borrow().click_duration_ms(self.click.get());
        if let (Some((old, _)), Some(x)) = (&from, part.filter(|x| *x < 1.0)) {
            let new = self.still_picture(0);
            let (a, b) = fx::transition_frame(fx.kind, fx.direction, x);
            snap.push_clip(&whole_slide);
            let layer = |t: &gdk::Texture, l: Layer| {
                if l.opacity <= 0.0 {
                    return;
                }
                snap.save();
                snap.translate(&graphene::Point::new((p.0 + f64::from(l.dx) * p.2) as f32, (p.1 + f64::from(l.dy) * p.3) as f32));
                if l.scale != 1.0 {
                    let c = graphene::Point::new((p.2 / 2.0) as f32, (p.3 / 2.0) as f32);
                    snap.translate(&c);
                    snap.scale(l.scale, l.scale);
                    snap.translate(&graphene::Point::new(-c.x(), -c.y()));
                }
                let q = l.clip;
                snap.push_clip(&graphene::Rect::new(q.0 * p.2 as f32, q.1 * p.3 as f32, (q.2 - q.0) * p.2 as f32, (q.3 - q.1) * p.3 as f32));
                snap.push_opacity(f64::from(l.opacity));
                snap.append_scaled_texture(t, gsk::ScalingFilter::Linear, &r(0.0, 0.0, p.2, p.3));
                snap.pop();
                snap.pop();
                snap.restore();
            };
            if let Some(new) = new {
                if fx::incoming_on_top(fx.kind, fx.direction) {
                    layer(old, a);
                    layer(&new, b);
                } else {
                    layer(&new, b);
                    layer(old, a);
                }
            }
            snap.pop();
            return;
        }
        if running {
            let cr = snap.append_cairo(&whole_slide);
            cr.rectangle(p.0, p.1, p.2, p.3);
            cr.clip();
            cr.translate(p.0, p.1);
            self.paint(&cr, self.slide.get(), self.click.get(), now, p.2, p.3);
        } else if let Some(t) = self.still_picture(u32::MAX) {
            snap.append_texture(&t, &whole_slide);
        }
        if !self.typed.borrow().is_empty() {
            let cr = snap.append_cairo(&whole);
            let l = voffice_draw::fonts::layout(&format!("Slide {} ↵", self.typed.borrow()), &voffice_draw::fonts::desc(Some("Paper Mono"), 16.0, true, false));
            let (tw, th) = voffice_draw::fonts::size(&l);
            cr.fill_rect(20.0, h - th - 36.0, tw + 24.0, th + 16.0, 0xE0F7_F5F0);
            cr.color(0xFF1A_1917);
            cr.text(32.0, h - th - 28.0, &l);
        }
    }

    /// The slide while nothing on it moves.
    fn still_picture(&self, t: u32) -> Option<gdk::Texture> {
        let key = (self.slide.get(), self.click.get().wrapping_mul(2) + u32::from(t == 0), self.canvas.width(), self.canvas.height());
        if let Some((k, x)) = &*self.still.borrow() {
            if *k == key {
                return Some(x.clone());
            }
        }
        let x = self.picture(self.slide.get(), self.click.get(), t)?;
        self.still.replace(Some((key, x.clone())));
        Some(x)
    }

    /// Draws again for as long as something moves.
    fn tick(&self) {
        self.canvas.queue_draw();
        if self.ticking.replace(true) {
            return;
        }
        let me = self.me.clone();
        self.canvas.add_tick_callback(move |c, _| {
            let Some(s) = me.upgrade() else { return glib::ControlFlow::Break };
            c.queue_draw();
            let fx = s.deck.slides[s.slide.get()].fx.unwrap_or_default();
            let going = s.from.borrow().as_ref().map(|f| f.1.elapsed().as_millis() < u128::from(fx.duration_or_default()));
            if going == Some(true) {
                return glib::ControlFlow::Continue;
            }
            if going == Some(false) {
                // The slide is there: now its own animations start.
                s.from.replace(None);
                s.since.set(Instant::now());
            }
            if s.since.get().elapsed().as_millis() <= u128::from(s.line.borrow().click_duration_ms(s.click.get())) + 60 {
                return glib::ControlFlow::Continue;
            }
            s.ticking.set(false);
            glib::ControlFlow::Break
        });
    }

    // ---------------------------------------------------------------- input

    fn key(&self, key: gdk::Key) -> bool {
        use gdk::Key as K;
        if let Some(d) = key.to_unicode().filter(char::is_ascii_digit) {
            self.typed.borrow_mut().push(d);
            self.canvas.queue_draw();
            return true;
        }
        let typed = std::mem::take(&mut *self.typed.borrow_mut());
        match key {
            K::Return | K::KP_Enter if !typed.is_empty() => {
                if let Some(i) = typed.parse::<usize>().ok().and_then(|n| n.checked_sub(1)).filter(|i| *i < self.deck.slides.len()) {
                    self.cover.set(0);
                    self.jump(i, false, false);
                }
                self.canvas.queue_draw();
            }
            K::Right | K::Down | K::Page_Down | K::space | K::Return | K::KP_Enter | K::n | K::N => self.forward(),
            K::Left | K::Up | K::Page_Up | K::BackSpace | K::p | K::P => self.back(),
            K::Home => {
                self.cover.set(0);
                if let Some(i) = self.deck.slides.iter().position(|s| !s.hidden) {
                    self.jump(i, false, false);
                }
            }
            K::End => {
                self.cover.set(0);
                if let Some(i) = self.deck.slides.iter().rposition(|s| !s.hidden) {
                    self.jump(i, false, true);
                }
            }
            K::b | K::B | K::period => self.cover(1),
            K::w | K::W | K::comma => self.cover(2),
            K::Escape | K::q | K::F5 => self.win.close(),
            _ => return false,
        }
        true
    }

    fn cover(&self, k: u8) {
        self.cover.set(if self.cover.get() == k { 0 } else { k });
        self.canvas.queue_draw();
    }

    fn connect(self: &Rc<Show>) {
        let me = self.me.clone();
        self.canvas.on_draw(move |s, w, h| {
            if let Some(x) = me.upgrade() {
                x.draw(s, w, h);
            }
        });
        let me = self.me.clone();
        self.canvas.on_resize(move |_, _| {
            if let Some(x) = me.upgrade() {
                x.still.replace(None);
            }
        });
        let k = gtk::EventControllerKey::new();
        let me = self.me.clone();
        k.connect_key_pressed(move |_, key, _, _| me.upgrade().is_some_and(|s| s.key(key)).into());
        self.canvas.add_controller(k);
        let g = gtk::GestureClick::builder().button(0).build();
        let me = self.me.clone();
        g.connect_released(move |g, _, x, y| {
            let Some(s) = me.upgrade() else { return };
            if g.current_button() == gdk::BUTTON_SECONDARY {
                return s.back();
            }
            // A click on an object with a link opens the link.
            let p = s.place();
            let (fx, fy) = (((x - p.0) / p.2) as f32, ((y - p.1) / p.3) as f32);
            let link = s.deck.slides[s.slide.get()].shapes.iter().rev().find(|q| fx >= q.x && fx <= q.x + q.w && fy >= q.y && fy <= q.y + q.h && q.link.is_some()).and_then(|q| q.link.clone());
            match link {
                Some(l) if s.cover.get() == 0 => crate::window::open_link(s.view.upgrade().and_then(|v| v.host.window()).as_ref(), &l),
                _ => s.forward(),
            }
        });
        self.canvas.add_controller(g);
        // The pointer hides when it rests.
        let m = gtk::EventControllerMotion::new();
        let me = self.me.clone();
        let last = Cell::new((0.0, 0.0));
        m.connect_motion(move |_, x, y| {
            if last.replace((x, y)) == (x, y) {
                return;
            }
            if let Some(s) = me.upgrade() {
                s.canvas.set_cursor_from_name(Some("default"));
                s.pointer.run(1800, ui::weak(&s.me, |s| s.canvas.set_cursor_from_name(Some("none"))));
            }
        });
        self.canvas.add_controller(m);
        self.canvas.set_cursor_from_name(Some("none"));
        // The document goes to the slide where the show ended.
        let me = self.me.clone();
        self.win.connect_close_request(move |_| {
            if let Some(s) = me.upgrade() {
                s.next.stop();
                if let Some(v) = s.view.upgrade() {
                    v.go_slide(s.slide.get());
                    v.canvas.grab_focus();
                }
            }
            glib::Propagation::Proceed
        });
    }
}
