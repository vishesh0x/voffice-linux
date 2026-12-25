//! The widget that every document view draws on: it scrolls in a `gtk::ScrolledWindow`, calls a drawing function with
//! the part that shows, and tells screen readers the text.

use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

/// The text of a canvas for screen readers. Offsets are characters.
pub trait Reader {
    fn text(&self) -> String;
    fn caret(&self) -> u32;
    fn selection(&self) -> Option<(u32, u32)>;
}

type Draw = Box<dyn Fn(&gtk::Snapshot, f64, f64)>;

mod imp {
    use super::*;

    #[derive(glib::Properties)]
    #[properties(wrapper_type = super::Canvas)]
    pub struct Canvas {
        #[property(get, set = Self::set_hadj, override_interface = gtk::Scrollable, nullable)]
        pub hadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set = Self::set_vadj, override_interface = gtk::Scrollable, nullable)]
        pub vadjustment: RefCell<Option<gtk::Adjustment>>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Natural))]
        pub hscroll_policy: Cell<gtk::ScrollablePolicy>,
        #[property(get, set, override_interface = gtk::Scrollable, builder(gtk::ScrollablePolicy::Natural))]
        pub vscroll_policy: Cell<gtk::ScrollablePolicy>,
        pub content: Cell<(f64, f64)>,
        /// The width of the view when the pages were set.
        pub seen: Cell<f64>,
        pub draw: RefCell<Option<Draw>>,
        pub resized: RefCell<Option<Box<dyn Fn(f64, f64)>>>,
        pub reader: RefCell<Option<Rc<dyn Reader>>>,
        pub handlers: RefCell<[Option<(gtk::Adjustment, glib::SignalHandlerId)>; 2]>,
        /// The scroll place to use as soon as the content is large enough.
        pub wish: Cell<Option<(f64, f64)>>,
    }

    impl Default for Canvas {
        fn default() -> Canvas {
            Canvas {
                hadjustment: Default::default(),
                vadjustment: Default::default(),
                hscroll_policy: Cell::new(gtk::ScrollablePolicy::Natural),
                vscroll_policy: Cell::new(gtk::ScrollablePolicy::Natural),
                content: Default::default(),
                seen: Cell::new(0.0),
                draw: Default::default(),
                resized: Default::default(),
                reader: Default::default(),
                handlers: Default::default(),
                wish: Default::default(),
            }
        }
    }

    impl Canvas {
        fn follow(&self, k: usize, adj: &Option<gtk::Adjustment>) {
            if let Some((a, id)) = self.handlers.borrow_mut()[k].take() {
                a.disconnect(id);
            }
            if let Some(a) = adj {
                let weak = self.obj().downgrade();
                let id = a.connect_value_changed(move |_| {
                    if let Some(o) = weak.upgrade() {
                        o.queue_draw();
                    }
                });
                self.handlers.borrow_mut()[k] = Some((a.clone(), id));
            }
        }

        fn set_hadj(&self, a: Option<gtk::Adjustment>) {
            self.follow(0, &a);
            self.hadjustment.replace(a);
            self.adjust();
        }

        fn set_vadj(&self, a: Option<gtk::Adjustment>) {
            self.follow(1, &a);
            self.vadjustment.replace(a);
            self.adjust();
        }

        pub fn adjust(&self) {
            let o = self.obj();
            let (w, h) = (f64::from(o.width()), f64::from(o.height()));
            if w <= 0.0 || h <= 0.0 {
                return;
            }
            let (cw, ch) = self.content.get();
            let set = |a: &Option<gtk::Adjustment>, content: f64, view: f64, wish: Option<f64>| {
                if let Some(a) = a {
                    let v = wish.unwrap_or(a.value()).clamp(0.0, (content - view).max(0.0));
                    a.configure(v, 0.0, content.max(view), 40.0, (view - 40.0).max(1.0), view);
                }
            };
            let wish = self.wish.take();
            let (ha, va) = (self.hadjustment.borrow().clone(), self.vadjustment.borrow().clone());
            set(&ha, cw, w, wish.map(|p| p.0));
            set(&va, ch, h, wish.map(|p| p.1));
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Canvas {
        const NAME: &'static str = "VofficeCanvas";
        type Type = super::Canvas;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable, gtk::AccessibleText);

        fn class_init(klass: &mut Self::Class) {
            klass.set_css_name("canvas");
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Canvas {
        fn dispose(&self) {
            self.follow(0, &None);
            self.follow(1, &None);
        }
    }

    impl WidgetImpl for Canvas {
        fn measure(&self, orientation: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let (w, h) = self.content.get();
            let n = if orientation == gtk::Orientation::Horizontal { w } else { h };
            (0, n.ceil().clamp(0.0, 30_000.0) as i32, -1, -1)
        }

        fn size_allocate(&self, w: i32, h: i32, _: i32) {
            // The view may ask for another content size here (a page that fits the window), so it comes first.
            if let Some(f) = &*self.resized.borrow() {
                f(f64::from(w), f64::from(h));
            }
            self.adjust();
        }

        fn snapshot(&self, snap: &gtk::Snapshot) {
            let o = self.obj();
            let (w, h) = (f64::from(o.width()), f64::from(o.height()));
            snap.push_clip(&gtk::graphene::Rect::new(0.0, 0.0, w as f32, h as f32));
            if let Some(f) = &*self.draw.borrow() {
                f(snap, w, h);
            }
            snap.pop();
        }
    }

    impl ScrollableImpl for Canvas {}

    impl AccessibleTextImpl for Canvas {
        fn attributes(&self, _: u32) -> Vec<(gtk::AccessibleTextRange, glib::GString, glib::GString)> {
            Vec::new()
        }
        fn default_attributes(&self) -> Vec<(glib::GString, glib::GString)> {
            Vec::new()
        }
        fn caret_position(&self) -> u32 {
            self.reader.borrow().as_ref().map_or(0, |r| r.caret())
        }
        fn contents(&self, start: u32, end: u32) -> Option<glib::Bytes> {
            let r = self.reader.borrow().clone()?;
            let mut s: String = r.text().chars().skip(start as usize).take(end.saturating_sub(start) as usize).collect();
            s.push('\0');
            Some(glib::Bytes::from_owned(s.into_bytes()))
        }
        fn contents_at(&self, offset: u32, granularity: gtk::AccessibleTextGranularity) -> Option<(u32, u32, glib::Bytes)> {
            use gtk::AccessibleTextGranularity as G;
            let r = self.reader.borrow().clone()?;
            let chars: Vec<char> = r.text().chars().collect();
            let at = (offset as usize).min(chars.len());
            let stop: fn(char) -> bool = match granularity {
                G::Character => |_| true,
                G::Word => |c| c.is_whitespace(),
                G::Sentence => |c| matches!(c, '.' | '!' | '?' | '\n'),
                _ => |c| c == '\n',
            };
            let (a, b) = if granularity == G::Character {
                (at, (at + 1).min(chars.len()))
            } else {
                let a = chars[..at].iter().rposition(|c| stop(*c)).map_or(0, |i| i + 1);
                let b = chars[at..].iter().position(|c| stop(*c)).map_or(chars.len(), |i| at + i + 1);
                (a, b)
            };
            let mut s: String = chars[a..b].iter().collect();
            s.push('\0');
            Some((a as u32, b as u32, glib::Bytes::from_owned(s.into_bytes())))
        }
        fn selection(&self) -> Vec<gtk::AccessibleTextRange> {
            let s = self.reader.borrow().as_ref().and_then(|r| r.selection());
            s.map(|(a, b)| vec![gtk::AccessibleTextRange::new(a as usize, (b - a) as usize)]).unwrap_or_default()
        }
    }
}

glib::wrapper! {
    pub struct Canvas(ObjectSubclass<imp::Canvas>)
        @extends gtk::Widget,
        @implements gtk::Scrollable, gtk::AccessibleText, gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Canvas {
    pub fn new(role: gtk::AccessibleRole, label: &str) -> Canvas {
        let c: Canvas = glib::Object::builder().property("accessible-role", role).build();
        c.set_focusable(true);
        c.set_hexpand(true);
        c.set_vexpand(true);
        c.update_property(&[gtk::accessible::Property::Label(&crate::i18n::t(label))]);
        c
    }

    /// The canvas in a scroller.
    pub fn scroller(&self) -> gtk::ScrolledWindow {
        gtk::ScrolledWindow::builder().child(self).hexpand(true).vexpand(true).build()
    }

    /// `f(snapshot, width, height)` draws the visible part; `scroll` tells where that part is.
    pub fn on_draw(&self, f: impl Fn(&gtk::Snapshot, f64, f64) + 'static) {
        self.imp().draw.replace(Some(Box::new(f)));
    }

    /// Called with the new size of the widget, before it draws.
    pub fn on_resize(&self, f: impl Fn(f64, f64) + 'static) {
        self.imp().resized.replace(Some(Box::new(f)));
    }

    pub fn set_reader(&self, r: Rc<dyn Reader>) {
        self.imp().reader.replace(Some(r));
    }

    pub fn set_content(&self, w: f64, h: f64) {
        let i = self.imp();
        if i.content.replace((w, h)) != (w, h) {
            i.adjust();
        }
        self.queue_draw();
    }

    /// The same for pages: what is in the middle from left to right stays there, and new pages start in the middle.
    pub fn set_pages(&self, w: f64, h: f64) {
        let i = self.imp();
        let old = i.content.get().0;
        let view = f64::from(self.width());
        let seen = i.seen.replace(view);
        let at = self.scroll().0;
        self.set_content(w, h);
        if view > 0.0 && (old, seen) != (w, view) {
            let mid = if old <= seen || seen <= 0.0 { 0.5 } else { (at + seen / 2.0) / old };
            if let Some(a) = self.hadjustment() {
                a.set_value(mid * w - view / 2.0);
            }
        }
    }

    pub fn scroll(&self) -> (f64, f64) {
        let v = |a: Option<gtk::Adjustment>| a.map_or(0.0, |a| a.value().round());
        (v(self.hadjustment()), v(self.vadjustment()))
    }

    pub fn scroll_to(&self, x: f64, y: f64) {
        if self.width() == 0 {
            self.imp().wish.set(Some((x, y)));
            return;
        }
        if let Some(a) = self.hadjustment() {
            a.set_value(x);
        }
        if let Some(a) = self.vadjustment() {
            a.set_value(y);
        }
    }

    /// Scrolls just enough to show a box of the content.
    pub fn reveal(&self, x: f64, y: f64, w: f64, h: f64, margin: f64) {
        let (sx, sy) = self.scroll();
        let near = |s: f64, view: f64, a: f64, size: f64| {
            if size + 2.0 * margin >= view || a - margin < s {
                (a - margin).max(0.0)
            } else if a + size + margin > s + view {
                a + size + margin - view
            } else {
                s
            }
        };
        if self.width() == 0 {
            self.imp().wish.set(Some(((x - margin).max(0.0), (y - margin).max(0.0))));
            return;
        }
        let nx = near(sx, f64::from(self.width()), x, w);
        let ny = near(sy, f64::from(self.height()), y, h);
        if (nx, ny) != (sx, sy) {
            self.scroll_to(nx, ny);
        }
    }

    /// Ctrl and the wheel, or two fingers: `f(factor, x, y)` with the point that must stay in place.
    pub fn on_zoom(&self, f: impl Fn(f64, f64, f64) + 'static) {
        let f = Rc::new(f);
        let at = Rc::new(Cell::new((0.0, 0.0)));
        let m = gtk::EventControllerMotion::new();
        let p = at.clone();
        m.connect_motion(move |_, x, y| p.set((x, y)));
        self.add_controller(m);
        let s = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        s.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (g, p) = (f.clone(), at.clone());
        s.connect_scroll(move |c, _, dy| {
            if !c.current_event_state().contains(gtk::gdk::ModifierType::CONTROL_MASK) {
                return glib::Propagation::Proceed;
            }
            let (x, y) = p.get();
            let step = if c.unit() == gtk::gdk::ScrollUnit::Wheel { dy * 0.1 } else { dy * 0.005 };
            g((-step).exp(), x, y);
            glib::Propagation::Stop
        });
        self.add_controller(s);
        let z = gtk::GestureZoom::new();
        let last = Rc::new(Cell::new(1.0));
        let l = last.clone();
        z.connect_begin(move |_, _| l.set(1.0));
        z.connect_scale_changed(move |z, scale| {
            let (x, y) = z.bounding_box_center().unwrap_or(at.get());
            f(scale / last.replace(scale), x, y);
        });
        self.add_controller(z);
    }
}
