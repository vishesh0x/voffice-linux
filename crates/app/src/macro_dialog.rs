//! A dialog that a macro shows. The macro keeps it: here it gets controls, and what the person does goes back to the macro.

use crate::i18n::t;
use adw::prelude::*;
use documents_core::macros::dialog::{Act, Change, Control, Dialog, Event, Given, Kind};
use gtk::{gdk, glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

/// The controls here need more room than those of Windows, for which most dialogs were made.
const MORE: f64 = 1.3;

fn px(v: i32) -> i32 {
    (f64::from(v) * 96.0 / 2540.0 * MORE).round() as i32
}

/// A control on the screen, and what gives it new values.
struct Held {
    widget: gtk::Widget,
    update: Box<dyn Fn(&Control)>,
}

pub struct Shown {
    pub id: u32,
    dialog: adw::Dialog,
    title: adw::WindowTitle,
    room: gtk::Fixed,
    held: RefCell<Vec<Held>>,
    /// Buttons that nobody sees, one for each group of radio buttons.
    groups: RefCell<Vec<gtk::CheckButton>>,
    now: RefCell<Dialog>,
    /// The macro changes a control: that is nothing that the person did.
    quiet: Cell<bool>,
    say: Box<dyn Fn(Event)>,
    me: Weak<Shown>,
}

impl Shown {
    /// `say` gets what the person does, `stop` ends the macro.
    pub fn open(parent: &impl IsA<gtk::Widget>, id: u32, d: Dialog, from: &str, say: impl Fn(Event) + 'static, stop: impl Fn() + 'static) -> Rc<Shown> {
        let room = gtk::Fixed::builder().margin_top(12).margin_bottom(12).margin_start(12).margin_end(12).build();
        room.add_css_class("macro-room");
        let scroll = gtk::ScrolledWindow::builder().child(&room).propagate_natural_width(true).propagate_natural_height(true).max_content_height(640).max_content_width(1000).build();
        let title = adw::WindowTitle::new(&d.title, from);
        let head = adw::HeaderBar::builder().title_widget(&title).build();
        let end = gtk::Button::builder().label(&*t("Stop")).tooltip_text(&*t("Stop the macro")).build();
        end.connect_clicked(move |_| stop());
        head.pack_start(&end);
        let view = adw::ToolbarView::builder().content(&scroll).build();
        view.add_top_bar(&head);
        let dialog = adw::Dialog::builder().title(&d.title).child(&view).follows_content_size(true).width_request(320).height_request(160).can_close(false).build();
        let s = Rc::new_cyclic(|me| Shown { id, dialog, title, room, held: RefCell::default(), groups: RefCell::default(), now: RefCell::new(d), quiet: Cell::new(false), say: Box::new(say), me: me.clone() });
        s.size();
        let n = s.now.borrow().controls.len();
        (0..n).for_each(|i| s.add(i));
        s.places();
        let me = s.me.clone();
        // Only the macro can close it. Its own Cancel button counts for Escape and for the button of the window.
        s.dialog.connect_close_attempt(move |_| {
            let Some(s) = me.upgrade() else { return };
            let cancel = {
                let d = s.now.borrow();
                (0..d.controls.len()).find(|i| d.controls[*i].cancel && d.controls[*i].kind == Kind::Button && d.shows(*i) && d.controls[*i].enabled)
            };
            (s.say)(cancel.map_or(Event::new(s.id, None, Act::Close), |i| Event::new(s.id, Some(i), Act::Click)));
        });
        s.dialog.present(Some(parent));
        s.first();
        s
    }

    pub fn close(&self) {
        crate::ui::shut(&self.dialog);
    }

    /// The keys go to the first field or button in the order of the dialog.
    fn first(&self) {
        let d = self.now.borrow();
        let mut l: Vec<usize> = (0..d.controls.len()).filter(|i| d.shows(*i) && d.controls[*i].enabled && !matches!(d.controls[*i].kind, Kind::Label | Kind::Frame | Kind::Page | Kind::Line | Kind::Picture | Kind::Progress)).collect();
        l.sort_by_key(|i| (d.controls[*i].order < 0, d.controls[*i].order));
        if let Some(i) = l.first() {
            self.dialog.set_focus(Some(&self.held.borrow()[*i].widget));
        }
    }

    fn size(&self) {
        let d = self.now.borrow();
        self.room.set_size_request(px(d.w), px(d.h));
    }

    fn send(&self, e: Event) {
        if !self.quiet.get() {
            (self.say)(e);
        }
    }

    /// A new value from the person. The dialog here knows it too, so that the next change of the macro starts from it.
    fn given(&self, i: usize, g: Given) {
        if self.quiet.get() {
            return;
        }
        let e = {
            let mut d = self.now.borrow_mut();
            let c = &mut d.controls[i];
            let e = match &g {
                Given::Text(t) if *t == c.value => return,
                Given::Text(t) => Event::text(self.id, i, &c.value, t),
                _ => Event::change(self.id, i, g.clone()),
            };
            match g {
                Given::Text(t) => c.value = t,
                Given::On(on) => c.on = on,
                Given::Picked(l) => c.picked = l,
                Given::Number(n) => c.now = n,
            }
            e
        };
        (self.say)(e);
    }

    /// The macro changed something.
    pub fn change(&self, c: Change) {
        self.quiet.set(true);
        {
            let mut d = self.now.borrow_mut();
            let l = std::mem::take(&mut d.controls);
            *d = Dialog { controls: l, ..c.dialog };
        }
        let title = self.now.borrow().title.clone();
        self.title.set_title(&title);
        self.dialog.set_title(&title);
        self.size();
        for (i, x) in c.controls {
            let new = {
                let mut d = self.now.borrow_mut();
                let new = i >= d.controls.len();
                if new { d.controls.push(x.clone()) } else { d.controls[i] = x.clone() }
                new
            };
            if new {
                self.add(i);
            } else if let Some(h) = self.held.borrow().get(i) {
                (h.update)(&x);
            }
        }
        self.places();
        self.quiet.set(false);
        if let Some(h) = c.focus.and_then(|i| self.held.borrow().get(i).map(|h| h.widget.clone())) {
            h.grab_focus();
        }
    }

    /// Where a control stands, in the units of the dialog: its place counts from the corner of what holds it.
    fn corner(d: &Dialog, i: usize) -> (i32, i32) {
        let (mut x, mut y, mut at) = (0, 0, Some(i));
        for _ in 0..64 {
            let Some(c) = at.and_then(|i| d.controls.get(i)) else { break };
            if c.kind != Kind::Page {
                x += c.x;
                y += c.y;
            } else {
                // The titles of the pages stand over them.
                y += 700;
            }
            at = c.parent;
        }
        (x, y)
    }

    fn places(&self) {
        let d = self.now.borrow();
        for (i, h) in self.held.borrow().iter().enumerate() {
            let c = &d.controls[i];
            let (x, y) = Shown::corner(&d, i);
            self.room.move_(&h.widget, f64::from(px(x)), f64::from(px(y)));
            h.widget.set_size_request(px(c.w).max(1), if c.kind == Kind::Tabs { -1 } else { px(c.h).max(1) });
            h.widget.set_visible(c.kind != Kind::Page && d.shows(i));
            h.widget.set_sensitive(c.enabled);
        }
        let default = (0..d.controls.len()).find(|i| d.controls[*i].default && d.controls[*i].kind == Kind::Button && d.shows(*i));
        self.dialog.set_default_widget(default.map(|i| self.held.borrow()[i].widget.clone()).as_ref());
    }

    fn add(&self, i: usize) {
        let c = self.now.borrow().controls[i].clone();
        let (widget, update) = self.make(i, &c);
        update(&c);
        self.room.put(&widget, 0.0, 0.0);
        if !c.tip.is_empty() {
            widget.set_tooltip_text(Some(&c.tip));
        }
        if !matches!(c.kind, Kind::Label | Kind::Frame | Kind::Page | Kind::Line | Kind::Picture | Kind::Progress) {
            let f = gtk::EventControllerFocus::new();
            let (a, b) = (self.me.clone(), self.me.clone());
            f.connect_enter(move |_| {
                if let Some(s) = a.upgrade() {
                    s.send(Event::new(s.id, Some(i), Act::Enter));
                }
            });
            f.connect_leave(move |_| {
                if let Some(s) = b.upgrade() {
                    s.send(Event::new(s.id, Some(i), Act::Leave));
                }
            });
            widget.add_controller(f);
        }
        self.held.borrow_mut().push(Held { widget, update });
    }

    /// The words on a control. In LibreOffice "~" stands before the letter that opens it with Alt.
    fn words(&self, text: &str) -> String {
        let t = text.replace('_', "__").replace("\r\n", "\n");
        if self.now.borrow().library.is_empty() { t } else { t.replacen('~', "_", 1) }
    }

    fn click(&self, i: usize) -> impl Fn() + 'static {
        let me = self.me.clone();
        move || {
            if let Some(s) = me.upgrade() {
                s.send(Event::new(s.id, Some(i), Act::Click));
            }
        }
    }

    fn give(&self, i: usize) -> Rc<dyn Fn(Given)> {
        let me = self.me.clone();
        Rc::new(move |g| {
            if let Some(s) = me.upgrade() {
                s.given(i, g);
            }
        })
    }

    fn make(&self, i: usize, c: &Control) -> (gtk::Widget, Box<dyn Fn(&Control)>) {
        let me = self.me.clone();
        // The letter that opens a control has no use on a label here.
        let basic = !self.now.borrow().library.is_empty();
        let plain = move |t: &str| t.replace("\r\n", "\n").replacen('~', "", usize::from(basic));
        let words = move |t: &str| me.upgrade().map_or_else(|| t.to_string(), |s| s.words(t));
        match c.kind {
            Kind::Label | Kind::Line if c.kind == Kind::Label || !c.text.is_empty() => {
                let l = gtk::Label::builder().wrap(true).wrap_mode(pango::WrapMode::WordChar).yalign(0.0).build();
                let g = gtk::GestureClick::new();
                let f = self.click(i);
                g.connect_released(move |_, _, _, _| f());
                l.add_controller(g);
                let x = l.clone();
                (l.upcast(), Box::new(move |c| {
                    x.set_text(&plain(&c.text));
                    x.set_xalign([0.0, 0.5, 1.0][usize::from(c.align.min(2))]);
                    x.set_justify([gtk::Justification::Left, gtk::Justification::Center, gtk::Justification::Right][usize::from(c.align.min(2))]);
                    x.set_attributes(Some(&letters(c)));
                }))
            }
            Kind::Line | Kind::Label => (gtk::Separator::new(if c.h > c.w { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }).upcast(), Box::new(|_| ())),
            Kind::Button => {
                let b = gtk::Button::builder().use_underline(true).build();
                let f = self.click(i);
                b.connect_clicked(move |_| f());
                let x = b.clone();
                (b.upcast(), Box::new(move |c| {
                    x.set_label(&words(&c.text));
                    if c.default { x.add_css_class("suggested-action") } else { x.remove_css_class("suggested-action") }
                }))
            }
            Kind::Toggle => {
                let b = gtk::ToggleButton::builder().use_underline(true).build();
                let g = self.give(i);
                b.connect_toggled(move |b| g(Given::On(Some(b.is_active()))));
                let x = b.clone();
                (b.upcast(), Box::new(move |c| {
                    x.set_label(&words(&c.text));
                    x.set_active(c.on == Some(true));
                }))
            }
            Kind::Check | Kind::Radio => {
                let b = gtk::CheckButton::builder().use_underline(true).build();
                if c.kind == Kind::Radio {
                    let d = self.now.borrow();
                    let first = (0..i).find(|k| d.controls[*k].kind == Kind::Radio && d.controls[*k].group == c.group && d.controls[*k].parent == c.parent);
                    let first = first.and_then(|k| self.held.borrow().get(k)?.widget.clone().downcast::<gtk::CheckButton>().ok());
                    // A radio button alone needs a group too, or it looks like a box.
                    let first = first.unwrap_or_else(|| {
                        let alone = gtk::CheckButton::new();
                        self.groups.borrow_mut().push(alone.clone());
                        alone
                    });
                    b.set_group(Some(&first));
                }
                let g = self.give(i);
                let radio = c.kind == Kind::Radio;
                b.connect_toggled(move |b| {
                    b.set_inconsistent(false);
                    // The macro knows itself that the others of the group are off now.
                    if !radio || b.is_active() {
                        g(Given::On(Some(b.is_active())));
                    }
                });
                let x = b.clone();
                (b.upcast(), Box::new(move |c| {
                    x.set_label(Some(&words(&c.text)));
                    x.set_active(c.on == Some(true));
                    x.set_inconsistent(c.on.is_none());
                }))
            }
            Kind::Text if c.lines => {
                let v = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(4).bottom_margin(4).left_margin(6).right_margin(6).accepts_tab(false).build();
                let g = self.give(i);
                v.buffer().connect_changed(move |b| g(Given::Text(b.text(&b.start_iter(), &b.end_iter(), false).to_string())));
                let s = gtk::ScrolledWindow::builder().child(&v).build();
                s.add_css_class("card");
                (s.upcast(), Box::new(move |c| {
                    let b = v.buffer();
                    if b.text(&b.start_iter(), &b.end_iter(), false) != c.value {
                        b.set_text(&c.value.replace("\r\n", "\n"));
                    }
                    v.set_editable(!c.locked);
                }))
            }
            Kind::Text => {
                let e = gtk::Entry::builder().activates_default(true).width_chars(1).build();
                let g = self.give(i);
                e.connect_changed(move |e| g(Given::Text(e.text().to_string())));
                let x = e.clone();
                (e.upcast(), Box::new(move |c| {
                    put(&x, &c.value);
                    x.set_editable(!c.locked);
                    x.set_visibility(!c.password);
                    x.set_max_length(c.limit.min(65_535) as i32);
                    EntryExt::set_alignment(&x, [0.0, 0.5, 1.0][usize::from(c.align.min(2))]);
                }))
            }
            Kind::List => self.list(i, c),
            Kind::Combo if c.typed => {
                let e = gtk::Entry::builder().activates_default(true).width_chars(1).hexpand(true).build();
                let g = self.give(i);
                e.connect_changed(move |e| g(Given::Text(e.text().to_string())));
                let rows = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
                let pop = gtk::Popover::builder().child(&gtk::ScrolledWindow::builder().child(&rows).propagate_natural_height(true).propagate_natural_width(true).max_content_height(280).build()).build();
                let b = gtk::MenuButton::builder().popover(&pop).build();
                crate::ui::name(&b, "Choices");
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                line.add_css_class("linked");
                line.append(&e);
                line.append(&b);
                let g = self.give(i);
                let x = e.clone();
                rows.connect_row_activated(move |_, r| {
                    pop.popdown();
                    if let Some(l) = r.child().and_downcast::<gtk::Label>() {
                        // The macro hears of the choice, not of the letters of its text.
                        g(Given::Picked(vec![r.index().max(0) as usize]));
                        put(&x, &l.text());
                    }
                });
                (line.upcast(), Box::new(move |c| {
                    rows.remove_all();
                    c.items.iter().take(5000).for_each(|r| rows.append(&gtk::Label::builder().label(r.join("   ")).xalign(0.0).build()));
                    put(&e, &c.value);
                    e.set_editable(!c.locked);
                }))
            }
            Kind::Combo => {
                let model = gtk::StringList::new(&[]);
                let b = gtk::DropDown::builder().model(&model).build();
                let g = self.give(i);
                b.connect_selected_notify(move |b| g(Given::Picked(Some(b.selected()).filter(|n| *n != gtk::INVALID_LIST_POSITION).map(|n| n as usize).into_iter().collect())));
                let x = b.clone();
                (b.upcast(), Box::new(move |c| {
                    fill(&model, &c.items);
                    x.set_selected(c.picked.first().map_or(gtk::INVALID_LIST_POSITION, |p| *p as u32));
                }))
            }
            Kind::Frame => {
                let f = gtk::Frame::new(None);
                f.set_can_target(false);
                let x = f.clone();
                (f.upcast(), Box::new(move |c| x.set_label(Some(c.text.as_str()).filter(|t| !t.is_empty()))))
            }
            Kind::Page => (gtk::Box::new(gtk::Orientation::Vertical, 0).upcast(), Box::new(|_| ())),
            Kind::Tabs => {
                let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                line.add_css_class("linked");
                line.set_valign(gtk::Align::Start);
                let (x, me) = (line.clone(), self.me.clone());
                (line.upcast(), Box::new(move |c| {
                    let Some(s) = me.upgrade() else { return };
                    while let Some(w) = x.first_child() {
                        x.remove(&w);
                    }
                    let d = s.now.borrow();
                    let mut titles: Vec<String> = d.controls.iter().filter(|p| p.kind == Kind::Page && p.parent == Some(i) && !p.name.is_empty()).map(|p| p.text.clone()).collect();
                    titles.extend(c.items.iter().filter_map(|r| r.first().cloned()));
                    for (k, t) in titles.iter().enumerate() {
                        let b = gtk::ToggleButton::builder().label(t).active(k as i32 == c.now).build();
                        let me = me.clone();
                        b.connect_clicked(move |_| {
                            let Some(s) = me.upgrade() else { return };
                            s.given(i, Given::Number(k as i32));
                            let c = s.now.borrow().controls[i].clone();
                            s.quiet.set(true);
                            (s.held.borrow()[i].update)(&c);
                            s.places();
                            s.quiet.set(false);
                        });
                        x.append(&b);
                    }
                }))
            }
            Kind::Picture => {
                let p = gtk::Picture::builder().can_shrink(true).build();
                let g = gtk::GestureClick::new();
                let f = self.click(i);
                g.connect_released(move |_, _, _, _| f());
                p.add_controller(g);
                let x = p.clone();
                (p.upcast(), Box::new(move |c| {
                    let pic = if c.picture.is_empty() { None } else { gdk::Texture::from_bytes(&glib::Bytes::from(&c.picture)).ok() };
                    x.set_paintable(pic.as_ref());
                }))
            }
            Kind::Spin => {
                let line = gtk::Box::new(if c.upright { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, 0);
                line.add_css_class("linked");
                let l = if c.upright { [("pan-up-symbolic", "More", Act::Up), ("pan-down-symbolic", "Less", Act::Down)] } else { [("pan-start-symbolic", "Less", Act::Down), ("pan-end-symbolic", "More", Act::Up)] };
                for (icon, name, act) in l {
                    let b = gtk::Button::builder().icon_name(icon).hexpand(true).vexpand(true).tooltip_text(&*t(name)).build();
                    crate::ui::name(&b, name);
                    let me = self.me.clone();
                    b.connect_clicked(move |_| {
                        if let Some(s) = me.upgrade() {
                            s.send(Event::new(s.id, Some(i), act));
                        }
                    });
                    line.append(&b);
                }
                (line.upcast(), Box::new(|_| ()))
            }
            Kind::Scroll => {
                let a = gtk::Adjustment::new(0.0, 0.0, 1.0, 1.0, 10.0, 0.0);
                let s = gtk::Scale::new(if c.upright { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal }, Some(&a));
                let g = self.give(i);
                a.connect_value_changed(move |a| g(Given::Number(a.value().round() as i32)));
                (s.upcast(), Box::new(move |c| a.configure(f64::from(c.now), f64::from(c.min.min(c.max)), f64::from(c.max.max(c.min)), f64::from(c.step.max(1)), f64::from(c.big_step.max(1)), 0.0)))
            }
            Kind::Progress => {
                let b = gtk::ProgressBar::new();
                b.set_valign(gtk::Align::Center);
                let x = b.clone();
                (b.upcast(), Box::new(move |c| x.set_fraction((f64::from(c.now - c.min) / f64::from((c.max - c.min).max(1))).clamp(0.0, 1.0))))
            }
        }
    }

    fn list(&self, i: usize, c: &Control) -> (gtk::Widget, Box<dyn Fn(&Control)>) {
        let model = gtk::StringList::new(&[]);
        let pick: gtk::SelectionModel = if c.many { gtk::MultiSelection::new(Some(model.clone())).upcast() } else { gtk::SingleSelection::builder().model(&model).autoselect(false).can_unselect(true).build().upcast() };
        let f = gtk::SignalListItemFactory::new();
        f.connect_setup(|_, o| {
            if let Some(o) = o.downcast_ref::<gtk::ListItem>() {
                o.set_child(Some(&gtk::Label::builder().xalign(0.0).build()));
            }
        });
        f.connect_bind(|_, o| {
            let Some(o) = o.downcast_ref::<gtk::ListItem>() else { return };
            if let (Some(l), Some(s)) = (o.child().and_downcast::<gtk::Label>(), o.item().and_downcast::<gtk::StringObject>()) {
                l.set_text(&s.string());
            }
        });
        let v = gtk::ListView::builder().model(&pick).factory(&f).build();
        let g = self.give(i);
        pick.connect_selection_changed(move |p, _, _| {
            let l = p.selection();
            g(Given::Picked((0..l.size() as u32).map(|k| l.nth(k) as usize).collect()));
        });
        let me = self.me.clone();
        v.connect_activate(move |_, _| {
            if let Some(s) = me.upgrade() {
                s.send(Event::new(s.id, Some(i), Act::Double));
            }
        });
        let s = gtk::ScrolledWindow::builder().child(&v).build();
        s.add_css_class("card");
        (s.upcast(), Box::new(move |c| {
            fill(&model, &c.items);
            pick.unselect_all();
            for p in &c.picked {
                pick.select_item(*p as u32, false);
            }
        }))
    }
}

fn put(e: &gtk::Entry, t: &str) {
    if e.text() != t {
        e.set_text(t);
        e.set_position(-1);
    }
}

fn fill(m: &gtk::StringList, items: &[Vec<String>]) {
    let l: Vec<String> = items.iter().map(|r| r.join("   ")).collect();
    let same = m.n_items() as usize == l.len() && l.iter().enumerate().all(|(i, t)| m.string(i as u32).is_some_and(|s| s == *t));
    if !same {
        m.splice(0, m.n_items(), &l.iter().map(String::as_str).collect::<Vec<_>>());
    }
}

/// The look of the letters of a label. A dark window keeps its own colour, because most dialogs have black letters.
fn letters(c: &Control) -> pango::AttrList {
    let l = pango::AttrList::new();
    if c.bold {
        l.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
    }
    if c.italic {
        l.insert(pango::AttrInt::new_style(pango::Style::Italic));
    }
    // The usual letters of a dialog have 8 or 9 points; larger ones are a title.
    if c.size > 200 {
        l.insert(pango::AttrFloat::new_scale((f64::from(c.size) / 180.0).clamp(1.0, 3.0)));
    }
    if let Some(k) = c.ink.filter(|k| *k != 0) {
        let f = |v: u32| (v & 0xFF) as u16 * 257;
        l.insert(pango::AttrColor::new_foreground(f(k >> 16), f(k >> 8), f(k)));
    }
    l
}
