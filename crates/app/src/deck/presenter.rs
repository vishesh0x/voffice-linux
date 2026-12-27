//! The presenter view: what the speaker sees while the show is on another screen. The slide now, what the next click brings,
//! the notes, the time since the start and the time of the day.

use super::show::Show;
use crate::canvas::Canvas;
use crate::i18n::t;
use crate::{settings, ui};
use adw::prelude::*;
use gtk::{gdk, glib};
use std::cell::Cell;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use voffice_draw::ink::Ink;

pub struct Presenter {
    pub win: gtk::Window,
    now: Canvas,
    next: Canvas,
    next_title: gtk::Label,
    count: gtk::Label,
    time: gtk::Label,
    clock: gtk::Label,
    pause: gtk::Button,
    notes: gtk::Label,
    /// When the time began to run, and what was there before the last pause.
    began: Cell<Option<Instant>>,
    before: Cell<Duration>,
    size: Cell<i32>,
}

/// The sizes of the notes, in tenths of the usual one.
const SIZES: std::ops::RangeInclusive<i32> = 8..=40;

fn label(class: &str) -> gtk::Label {
    let l = gtk::Label::new(None);
    l.add_css_class(class);
    l
}

fn button(icon: &str, tip: &str, me: &Weak<Show>, f: impl Fn(&Show) + 'static) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(&*t(tip)).focus_on_click(false).build();
    b.add_css_class("flat");
    ui::name(&b, tip);
    ui::on_click(&b, me, move |s| f(s));
    b
}

impl Presenter {
    pub fn new(show: &Weak<Show>, title: &str) -> Rc<Presenter> {
        let win = gtk::Window::builder().title(format!("{}: {title}", t("Presenter view"))).default_width(1100).default_height(700).build();
        win.add_css_class("presenter");
        let slide = |name: &str| {
            let c = Canvas::new(gtk::AccessibleRole::Img, name);
            c.add_css_class("show");
            c.set_hexpand(true);
            c.set_vexpand(true);
            c.set_focusable(false);
            c
        };
        let (now, next) = (slide("The slide now"), slide("What comes next"));
        for (c, coming) in [(&now, false), (&next, true)] {
            let me = show.clone();
            c.on_draw(move |snap, w, h| {
                if let Some(s) = me.upgrade() {
                    s.small(snap, w, h, coming);
                }
            });
        }
        let (count, time, clock) = (label("presenter-count"), label("presenter-time"), label("presenter-clock"));
        let next_title = label("label-caps");
        next_title.set_halign(gtk::Align::Start);
        let notes = label("words");
        notes.set_wrap(true);
        notes.set_xalign(0.0);
        notes.set_yalign(0.0);
        notes.set_selectable(false);
        notes.set_valign(gtk::Align::Start);

        let pause = gtk::Button::builder().icon_name("media-playback-pause-symbolic").focus_on_click(false).css_classes(["flat"]).build();
        ui::name(&pause, "Stop the time");
        let zero = gtk::Button::builder().icon_name("view-refresh-symbolic").tooltip_text(&*t("Start the time again from zero")).focus_on_click(false).css_classes(["flat"]).build();
        ui::name(&zero, "Start the time again from zero");
        let left = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        left.append(&time);
        left.append(&pause);
        left.append(&zero);
        let top = gtk::CenterBox::builder().start_widget(&left).center_widget(&count).end_widget(&clock).build();

        let side = gtk::Box::new(gtk::Orientation::Vertical, 6);
        side.append(&next_title);
        next.set_size_request(120, 66);
        side.append(&next);
        let words = gtk::Box::new(gtk::Orientation::Vertical, 6);
        let head = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        let title = label("label-caps");
        title.set_label(&t("Notes"));
        title.set_hexpand(true);
        title.set_halign(gtk::Align::Start);
        head.append(&title);
        let smaller = gtk::Button::builder().icon_name("zoom-out-symbolic").focus_on_click(false).css_classes(["flat"]).tooltip_text(&*t("Smaller notes")).build();
        let larger = gtk::Button::builder().icon_name("zoom-in-symbolic").focus_on_click(false).css_classes(["flat"]).tooltip_text(&*t("Larger notes")).build();
        ui::name(&smaller, "Smaller notes");
        ui::name(&larger, "Larger notes");
        head.append(&smaller);
        head.append(&larger);
        words.append(&head);
        let scroll = gtk::ScrolledWindow::builder().child(&notes).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        words.append(&scroll);
        let right = gtk::Paned::builder().orientation(gtk::Orientation::Vertical).start_child(&side).end_child(&words).shrink_start_child(false).shrink_end_child(false).position(230).build();
        let middle = gtk::Paned::builder().start_child(&now).end_child(&right).shrink_start_child(false).shrink_end_child(false).position(680).wide_handle(true).vexpand(true).build();
        now.set_size_request(200, 112);
        now.set_margin_end(14);
        right.set_margin_start(14);

        let foot = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        foot.set_halign(gtk::Align::Center);
        foot.append(&button("go-previous-symbolic", "Back", show, Show::back));
        foot.append(&button("go-next-symbolic", "Next", show, Show::forward));
        foot.append(&button("display-brightness-symbolic", "Make the screen black", show, |s| s.cover(1)));
        if gdk::Display::default().is_some_and(|d| d.monitors().n_items() > 1) {
            foot.append(&button("object-flip-horizontal-symbolic", "Change the two screens", show, Show::swap));
        }
        foot.append(&button("window-close-symbolic", "End the show", show, Show::end));

        let all = gtk::Box::new(gtk::Orientation::Vertical, 10);
        all.set_margin_start(16);
        all.set_margin_end(16);
        all.set_margin_top(10);
        all.set_margin_bottom(10);
        all.append(&top);
        all.append(&middle);
        all.append(&foot);
        // With no window manager that draws a title bar, the window has its own. A full screen hides it.
        win.set_titlebar(Some(&adw::HeaderBar::new()));
        // Beside other windows on a tiling desktop there is no room for two columns.
        let fit = adw::BreakpointBin::builder().child(&all).width_request(240).height_request(200).build();
        let narrow = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 640.0, adw::LengthUnit::Sp));
        narrow.add_setter(&middle, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
        narrow.add_setter(&middle, "position", Some(&250.to_value()));
        narrow.add_setter(&right, "position", Some(&160.to_value()));
        narrow.add_setter(&right, "margin-start", Some(&0.to_value()));
        narrow.add_setter(&now, "margin-end", Some(&0.to_value()));
        fit.add_breakpoint(narrow);
        win.set_child(Some(&fit));

        let size = settings::get("presenter-notes").and_then(|s| s.parse().ok()).filter(|s| SIZES.contains(s)).unwrap_or(16);
        let p = Rc::new(Presenter {
            win, now, next, next_title, count, time, clock, pause, notes,
            began: Cell::new(Some(Instant::now())),
            before: Cell::default(),
            size: Cell::new(size),
        });
        p.resize(0);
        for (b, d) in [(smaller, -2), (larger, 2)] {
            ui::on_click(&b, &Rc::downgrade(&p), move |p| p.resize(d));
        }
        ui::on_click(&p.pause, &Rc::downgrade(&p), |p| p.stop_or_go());
        ui::on_click(&zero, &Rc::downgrade(&p), |p| {
            p.before.set(Duration::ZERO);
            p.began.set(p.began.get().map(|_| Instant::now()));
            p.tick();
        });
        let k = gtk::EventControllerKey::new();
        k.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (me, own) = (show.clone(), Rc::downgrade(&p));
        k.connect_key_pressed(move |_, key, _, m| {
            if m.intersects(gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK) {
                return glib::Propagation::Proceed;
            }
            // Tab goes to the buttons, and Space and Enter press the one that has the focus.
            let button = own.upgrade().and_then(|p| gtk::prelude::RootExt::focus(&p.win)).is_some_and(|w| w.is::<gtk::Button>());
            if button && matches!(key, gdk::Key::space | gdk::Key::Return | gdk::Key::KP_Enter) {
                return glib::Propagation::Proceed;
            }
            me.upgrade().is_some_and(|s| s.key(key)).into()
        });
        p.win.add_controller(k);
        let me = show.clone();
        p.win.connect_close_request(move |_| {
            if let Some(s) = me.upgrade() {
                s.end();
            }
            glib::Propagation::Proceed
        });
        let own = Rc::downgrade(&p);
        glib::timeout_add_local(Duration::from_millis(250), move || match own.upgrade().filter(|p| p.win.is_visible() || p.before.get() == Duration::ZERO) {
            Some(p) => {
                p.tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        p.tick();
        p
    }

    fn resize(&self, d: i32) {
        let n = (self.size.get() + d).clamp(*SIZES.start(), *SIZES.end());
        self.size.set(n);
        if d != 0 {
            settings::set("presenter-notes", &n.to_string());
        }
        let a = gtk::pango::AttrList::new();
        a.insert(gtk::pango::AttrFloat::new_scale(f64::from(n) / 10.0));
        self.notes.set_attributes(Some(&a));
    }

    fn stop_or_go(&self) {
        let runs = self.began.get();
        if let Some(b) = runs {
            self.before.set(self.before.get() + b.elapsed());
            self.began.set(None);
        } else {
            self.began.set(Some(Instant::now()));
        }
        let (icon, tip) = if runs.is_some() { ("media-playback-start-symbolic", "Let the time run") } else { ("media-playback-pause-symbolic", "Stop the time") };
        self.pause.set_icon_name(icon);
        self.pause.set_tooltip_text(Some(&t(tip)));
        ui::name(&self.pause, tip);
        self.tick();
    }

    fn tick(&self) {
        let s = (self.before.get() + self.began.get().map_or(Duration::ZERO, |b| b.elapsed())).as_secs();
        let text = if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{:02}:{:02}", s / 60, s % 60) };
        if self.time.label() != text {
            self.time.set_label(&text);
        }
        if let Some(c) = glib::DateTime::now_local().ok().and_then(|d| d.format("%X").ok()).map(|c| short(&c)) {
            if self.clock.label() != c {
                self.clock.set_label(&c);
            }
        }
    }

    /// Shows another step of the show.
    pub fn sync(&self, slide: usize, all: usize, notes: &str, next: &str, typed: &str) {
        self.count.set_label(&if typed.is_empty() { format!("{} {} / {all}", t("Slide"), slide + 1) } else { format!("{} {typed} ↵", t("Slide")) });
        self.next_title.set_label(next);
        let empty = notes.trim().is_empty();
        self.notes.set_label(if empty { "" } else { notes });
        self.now.queue_draw();
        self.next.queue_draw();
    }
}

/// The time without its seconds: "14:05:09" is "14:05", and "02:05:09 PM" is "02:05 PM".
fn short(c: &str) -> String {
    let mut parts = c.splitn(3, ':');
    match (parts.next(), parts.next(), parts.next()) {
        (Some(h), Some(m), Some(s)) => format!("{h}:{m}{}", s.trim_start_matches(|c: char| c.is_ascii_digit())),
        _ => c.to_string(),
    }
}

/// Black behind a small slide, and a line around it.
pub fn frame(cr: &gtk::cairo::Context, x: f64, y: f64, w: f64, h: f64) {
    cr.frame_rect(x - 0.5, y - 0.5, w + 1.0, h + 1.0, 1.0, 0x60FF_FFFF);
}

