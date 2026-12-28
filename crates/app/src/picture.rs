//! The picture view.

use crate::i18n::t;
use crate::tf;
use crate::brand;
use crate::canvas::Canvas;
use crate::editor::{Ed, Editor, Folio, Host};
use crate::strip::{self, Zoom};
use crate::ui::{self, Acts};
use gtk::prelude::*;
use gtk::{gdk, gio, glib, graphene, gsk};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use voffice_draw::export::Pages;
use voffice_files::Content;

const EDGE: f64 = 24.0;

struct PictureView {
    me: Weak<PictureView>,
    host: Rc<Host>,
    bytes: Vec<u8>,
    canvas: Canvas,
    root: gtk::Widget,
    actions: gio::SimpleActionGroup,
    picture: RefCell<Option<(gdk::Texture, Rc<image::RgbaImage>)>>,
    failed: Cell<bool>,
    mode: Cell<Zoom>,
    /// Quarter turns to the right, for this view only.
    turns: Cell<i32>,
}

pub fn view(bytes: Vec<u8>, host: Rc<Host>) -> Ed {
    let canvas = Canvas::new(gtk::AccessibleRole::Img, "Picture");
    let v = Rc::new_cyclic(|me| PictureView { me: me.clone(), host, bytes, root: canvas.scroller().upcast(), canvas, actions: gio::SimpleActionGroup::new(), picture: RefCell::new(None), failed: Cell::new(false), mode: Cell::new(Zoom::Page), turns: Cell::new(0) });
    let me = v.me.clone();
    v.canvas.on_draw(move |s, w, h| {
        if let Some(v) = me.upgrade() {
            v.draw(s, w, h);
        }
    });
    v.canvas.on_resize(crate::picture::size(&v.me));
    let me = v.me.clone();
    v.canvas.on_zoom(move |f, x, y| {
        if let Some(v) = me.upgrade() {
            v.zoom_at(Zoom::Percent((v.percent() * f).clamp(2.0, 3200.0)), x, y);
        }
    });
    let a = Acts { group: v.actions.clone(), me: v.me.clone() };
    a.on("copy", |v| {
        if let Some((t, _)) = &*v.picture.borrow() {
            v.canvas.clipboard().set_texture(t);
            v.host.say("The picture is on the clipboard.");
        }
    });
    for (id, by) in [("turn-right", 1), ("turn-left", 3)] {
        a.on(id, move |v| {
            v.turns.set((v.turns.get() + by) % 4);
            v.lay_out();
        });
    }
    ui::keys(&v.canvas, &[("<Control>c", "ed.copy"), ("<Control>r", "ed.turn-right"), ("<Control><Shift>r", "ed.turn-left")]);
    let click = gtk::GestureClick::builder().button(0).build();
    let me = v.me.clone();
    click.connect_pressed(move |g, n, x, y| {
        let Some(v) = me.upgrade() else { return };
        v.canvas.grab_focus();
        if g.current_button() == gdk::BUTTON_SECONDARY {
            ui::context_menu(&v.canvas, x, y, &ui::menu(&[("Copy", "ed.copy"), ("Rotate right", "ed.turn-right"), ("Rotate left", "ed.turn-left"), ("", ""), ("Whole picture", "win.zoom::page"), ("Real size", "win.zoom::100")]));
        } else if n == 2 {
            v.zoom_at(if matches!(v.mode.get(), Zoom::Page) { Zoom::Percent(100.0) } else { Zoom::Page }, x, y);
        }
    });
    v.canvas.add_controller(click);
    let drag = gtk::GestureDrag::new();
    let from = Rc::new(Cell::new((0.0, 0.0)));
    let (me, f) = (v.me.clone(), from.clone());
    drag.connect_drag_begin(move |_, _, _| {
        if let Some(v) = me.upgrade() {
            f.set(v.canvas.scroll());
        }
    });
    let me = v.me.clone();
    drag.connect_drag_update(move |_, dx, dy| {
        if let Some(v) = me.upgrade() {
            v.canvas.scroll_to(from.get().0 - dx, from.get().1 - dy);
        }
    });
    v.canvas.add_controller(drag);
    let k = gtk::EventControllerKey::new();
    let me = v.me.clone();
    k.connect_key_pressed(move |_, key, _, m| {
        let Some(v) = me.upgrade().filter(|_| !m.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK)) else { return false.into() };
        let (x, y) = v.canvas.scroll();
        let (dx, dy) = match key {
            gdk::Key::Left => (-48.0, 0.0),
            gdk::Key::Right => (48.0, 0.0),
            gdk::Key::Up => (0.0, -48.0),
            gdk::Key::Down => (0.0, 48.0),
            _ => return false.into(),
        };
        v.canvas.scroll_to(x + dx, y + dy);
        true.into()
    });
    v.canvas.add_controller(k);
    let (me, b) = (v.me.clone(), v.bytes.clone());
    glib::spawn_future_local(async move {
        let r = gio::spawn_blocking(move || voffice_draw::pics::decode(&b)).await.ok().flatten();
        let Some(v) = me.upgrade() else { return };
        match r {
            Some(i) => {
                let t = gdk::MemoryTexture::new(i.width() as i32, i.height() as i32, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from(i.as_raw()), i.width() as usize * 4);
                v.canvas.update_property(&[gtk::accessible::Property::Description(&tf!("{a} by {b} pixels", a = i.width(), b = i.height()))]);
                v.picture.replace(Some((t.upcast(), Rc::new(i))));
            }
            None => {
                v.failed.set(true);
                v.host.say("Voffice cannot read this picture. The file is damaged or has another kind of data.");
            }
        }
        v.lay_out();
    });
    v
}

fn size(me: &Weak<PictureView>) -> impl Fn(f64, f64) + 'static {
    let me = me.clone();
    move |_, _| {
        if let Some(v) = me.upgrade() {
            v.lay_out();
        }
    }
}

impl PictureView {
    /// The size in pixels, turned as it shows.
    fn pixels(&self) -> Option<(f64, f64)> {
        let p = self.picture.borrow();
        let (w, h) = p.as_ref().map(|p| (f64::from(p.0.width()), f64::from(p.0.height())))?;
        Some(if self.turns.get() % 2 == 1 { (h, w) } else { (w, h) })
    }

    fn percent(&self) -> f64 {
        let Some((w, h)) = self.pixels() else { return 100.0 };
        let (vw, vh) = (f64::from(self.canvas.width()) - 2.0 * EDGE, f64::from(self.canvas.height()) - 2.0 * EDGE);
        match self.mode.get() {
            Zoom::Percent(p) => p,
            // A small picture is not blown up.
            Zoom::Width => (vw / w * 100.0).clamp(1.0, 3200.0),
            _ => ((vw / w).min(vh / h) * 100.0).clamp(1.0, 100.0),
        }
    }

    fn lay_out(&self) {
        if let Some((w, h)) = self.pixels() {
            let k = self.percent() / 100.0;
            self.canvas.set_content(w * k + 2.0 * EDGE, h * k + 2.0 * EDGE);
        }
        self.canvas.queue_draw();
        self.host.folio();
    }

    fn zoom_at(&self, z: Zoom, x: f64, y: f64) {
        let old = self.percent();
        let (sx, sy) = self.canvas.scroll();
        self.mode.set(z);
        self.lay_out();
        let k = self.percent() / old;
        self.canvas.scroll_to((sx + x) * k - x, (sy + y) * k - y);
    }

    fn draw(&self, snap: &gtk::Snapshot, vw: f64, vh: f64) {
        let p = self.picture.borrow();
        let (Some((t, _)), Some((w, h))) = (&*p, self.pixels()) else { return };
        let k = self.percent() / 100.0;
        let (w, h) = (w * k, h * k);
        let (sx, sy) = self.canvas.scroll();
        let x = if w + 2.0 * EDGE < vw { (vw - w) / 2.0 } else { EDGE - sx }.round();
        let y = if h + 2.0 * EDGE < vh { (vh - h) / 2.0 } else { EDGE - sy }.round();
        let r = graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
        snap.append_color(&brand::color(brand::RULE), &graphene::Rect::new(x as f32 - 1.0, y as f32 - 1.0, w as f32 + 2.0, h as f32 + 2.0));
        snap.push_clip(&r);
        // Squares under the clear parts.
        snap.append_color(&brand::rgba(0xFFFF_FFFF), &r);
        let s = 10.0;
        for j in (((-y).max(0.0) / s) as i32)..=(((vh - y).min(h)) / s) as i32 {
            for i in (((-x).max(0.0) / s) as i32)..=(((vw - x).min(w)) / s) as i32 {
                if (i + j) % 2 == 0 {
                    snap.append_color(&brand::rgba(0xFFE9_E7E2), &graphene::Rect::new((x + f64::from(i) * s) as f32, (y + f64::from(j) * s) as f32, s as f32, s as f32));
                }
            }
        }
        snap.save();
        snap.translate(&graphene::Point::new((x + w / 2.0) as f32, (y + h / 2.0) as f32));
        snap.rotate(self.turns.get() as f32 * 90.0);
        let (iw, ih) = (f64::from(t.width()) * k, f64::from(t.height()) * k);
        // Large pixels stay sharp, as a person who zooms in that far wants to see them.
        let how = if k >= 4.0 { gsk::ScalingFilter::Nearest } else { gsk::ScalingFilter::Trilinear };
        snap.append_scaled_texture(t, how, &graphene::Rect::new((-iw / 2.0) as f32, (-ih / 2.0) as f32, iw as f32, ih as f32));
        snap.restore();
        snap.pop();
    }
}

/// The picture on one sheet of A4.
struct Sheet {
    image: Rc<image::RgbaImage>,
    turns: i32,
}

impl Pages for Sheet {
    fn count(&self) -> usize {
        1
    }
    fn size(&self, _: usize) -> (f64, f64) {
        let wide = (self.image.width() > self.image.height()) != (self.turns % 2 == 1);
        if wide { (842.0, 595.0) } else { (595.0, 842.0) }
    }
    fn draw(&mut self, cr: &gtk::cairo::Context, _: usize) {
        let Some(s) = voffice_draw::pics::surface(&self.image) else { return };
        let (pw, ph) = self.size(0);
        let (w, h) = (f64::from(s.width()), f64::from(s.height()));
        let (tw, th) = if self.turns % 2 == 1 { (h, w) } else { (w, h) };
        let k = ((pw - 56.0) / tw).min((ph - 56.0) / th).min(1.5);
        let _ = cr.save();
        cr.translate(pw / 2.0, ph / 2.0);
        cr.rotate(f64::from(self.turns) * std::f64::consts::FRAC_PI_2);
        cr.scale(k, k);
        if cr.set_source_surface(&s, -w / 2.0, -h / 2.0).is_ok() {
            let _ = cr.paint();
        }
        let _ = cr.restore();
    }
}

impl Editor for PictureView {
    fn view(&self) -> gtk::Widget {
        self.root.clone()
    }
    fn tools(&self) -> Option<gtk::Widget> {
        let l: [gtk::Widget; 4] = [
            ui::icon_button("object-rotate-left-symbolic", "Rotate left (Ctrl+Shift+R)", "ed.turn-left").upcast(),
            ui::icon_button("object-rotate-right-symbolic", "Rotate right (Ctrl+R)", "ed.turn-right").upcast(),
            ui::separator().upcast(),
            ui::icon_button("edit-copy-symbolic", "Copy the picture (Ctrl+C)", "ed.copy").upcast(),
        ];
        Some(ui::bar(&l.iter().collect::<Vec<_>>()).upcast())
    }
    fn side(&self) -> Option<gtk::Widget> {
        None
    }
    fn actions(&self) -> gio::SimpleActionGroup {
        self.actions.clone()
    }
    fn with_content(&self, f: &mut dyn FnMut(&mut Content)) {
        f(&mut Content::Picture(self.bytes.clone()));
    }
    fn revision(&self) -> u64 {
        0
    }
    fn undo(&self) {}
    fn redo(&self) {}
    fn can(&self) -> (bool, bool) {
        (false, false)
    }
    fn zoom(&self, z: Zoom) {
        let now = self.percent();
        let z = match z {
            Zoom::In => Zoom::Percent(strip::step(now, true)),
            Zoom::Out => Zoom::Percent(strip::step(now, false)),
            z => z,
        };
        self.zoom_at(z, f64::from(self.canvas.width()) / 2.0, f64::from(self.canvas.height()) / 2.0);
    }
    fn folio(&self) -> Folio {
        let place = match self.pixels() {
            Some((w, h)) => tf!("{w} × {h} pixels", w = w, h = h),
            None if self.failed.get() => t("No picture").into_owned(),
            None => String::new(),
        };
        Folio { place, count: String::new(), zoom: self.percent() }
    }
    fn pages(&self) -> Result<Box<dyn Pages>, String> {
        let p = self.picture.borrow();
        let (_, image) = p.as_ref().ok_or("There is no picture to print.")?;
        Ok(Box::new(Sheet { image: image.clone(), turns: self.turns.get() }))
    }
    fn focus(&self) {
        self.canvas.grab_focus();
    }
}
