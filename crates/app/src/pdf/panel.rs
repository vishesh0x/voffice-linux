//! The lists at the side of a PDF: small pages, the contents, and the marks.

use super::render::Part;
use super::{dialogs, tools, PdfView};
use crate::brand;
use crate::canvas::Canvas;
use crate::i18n::t;
use crate::tf;
use crate::ui;
use documents_core::pdf_annot::AnnotInfo;
use gtk::prelude::*;
use gtk::{gdk, graphene};
use std::cell::{Cell, RefCell};
use std::collections::BTreeSet;
use std::rc::Rc;
use voffice_draw::ink::Ink;

const LEFT: f64 = 34.0;
const RIGHT: f64 = 14.0;
const GAP: f64 = 14.0;

pub struct Panel {
    pub root: gtk::Widget,
    canvas: Canvas,
    stack: gtk::Stack,
    outline: gtk::ListBox,
    marks: gtk::Box,
    picked: Rc<RefCell<BTreeSet<usize>>>,
    /// The page of the last click, where a click with Shift starts.
    from: Rc<Cell<usize>>,
    drop: Rc<Cell<Option<usize>>>,
    last: Cell<usize>,
    targets: Rc<RefCell<Vec<i32>>>,
}

/// The top, width and height of every small page, and the height of all.
fn rows(v: &PdfView, w: f64) -> (Vec<(f64, f64, f64)>, f64) {
    let sizes = v.sizes.borrow();
    let most = sizes.iter().map(|s| s.0).fold(1.0, f64::max);
    // Portrait pages stay small enough that a few of them show.
    let tall = sizes.iter().filter(|s| s.1 > s.0).count() * 2 > sizes.len();
    let room = (w - LEFT - RIGHT).clamp(20.0, 230.0).min(if tall { 150.0 } else { 230.0 });
    let mut y = GAP / 2.0;
    let l = sizes.iter().map(|s| {
        let tw = room * (s.0 / most).max(0.2);
        let th = (tw * s.1 / s.0).clamp(8.0, room * 3.0).round();
        let r = (y, tw, th);
        y += th + GAP;
        r
    }).collect();
    (l, y)
}

fn at(v: &PdfView, c: &Canvas, y: f64) -> f64 {
    let y = y + c.scroll().1;
    let (l, _) = rows(v, f64::from(c.width()));
    for (i, r) in l.iter().enumerate() {
        if y < r.0 + r.2 + GAP / 2.0 {
            return i as f64 + ((y - r.0 + GAP / 2.0) / (r.2 + GAP)).clamp(0.0, 0.999);
        }
    }
    l.len() as f64
}

fn empty(title: &str, words: &str) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(28).margin_start(16).margin_end(16).build();
    for (t, class) in [(title, "heading2"), (words, "words")] {
        let l = gtk::Label::builder().label(&*crate::i18n::t(t)).wrap(true).justify(gtk::Justification::Center).build();
        l.add_css_class(class);
        b.append(&l);
    }
    b
}

/// What people call a kind of mark.
pub fn kind(m: &AnnotInfo) -> &str {
    match m.kind.as_str() {
        "Text" => "Note",
        "FreeText" => "Text",
        "FreeTextCallout" => "Callout",
        "StrikeOut" => "Struck out",
        "Square" => "Box",
        "Ink" => "Drawing",
        "PolyLine" => "Line",
        "Stamp" if m.label == "Signature" => "Signature",
        "" => "Mark",
        k => k,
    }
}

impl Panel {
    pub fn new(v: &Rc<PdfView>) -> Panel {
        let canvas = Canvas::new(gtk::AccessibleRole::List, "Pages");
        canvas.set_hexpand(false);
        let outline = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        outline.add_css_class("navigation-sidebar");
        ui::name(&outline, "Contents");
        outline.set_placeholder(Some(&empty("No contents list.", "The file has no list of its chapters.")));
        let marks = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(8).margin_bottom(8).margin_start(8).margin_end(8).build();
        let scroll = |w: &gtk::Widget| gtk::ScrolledWindow::builder().child(w).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        let stack = gtk::Stack::new();
        stack.add_titled(&scroll(canvas.upcast_ref()), Some("pages"), &t("Pages"));
        stack.add_titled(&scroll(outline.upcast_ref()), Some("outline"), &t("Contents"));
        stack.add_titled(&scroll(marks.upcast_ref()), Some("marks"), &t("Marks"));
        let sw = ui::switcher(&stack);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.add_css_class("desk");
        col.add_css_class("side-list");
        col.append(&sw);
        col.append(&stack);
        let p = Panel { root: col.upcast(), canvas, stack, outline, marks, picked: Default::default(), from: Default::default(), drop: Default::default(), last: Cell::new(usize::MAX), targets: Default::default() };
        p.connect(v);
        p.refresh(v);
        p
    }

    pub fn redraw(&self) {
        self.canvas.queue_draw();
    }

    pub fn show_marks(&self) {
        self.stack.set_visible_child_name("marks");
    }

    /// The pages that a page command is for: the selected ones, or the one that shows.
    pub fn pages(&self, v: &PdfView) -> Vec<usize> {
        let l: Vec<usize> = self.picked.borrow().iter().copied().filter(|p| *p < v.ed.borrow().pages()).collect();
        if l.is_empty() { vec![v.page_now()] } else { l }
    }

    pub fn pick(&self, l: impl IntoIterator<Item = usize>) {
        self.picked.replace(l.into_iter().collect());
        self.canvas.queue_draw();
    }

    /// Keeps the small page of the page that shows in view.
    pub fn follow(&self, v: &PdfView) {
        let p = v.page_now();
        if self.last.replace(p) != p {
            let (l, _) = rows(v, f64::from(self.canvas.width()));
            if let Some(r) = l.get(p) {
                self.canvas.reveal(LEFT, r.0 - GAP, r.1, r.2 + 2.0 * GAP, 0.0);
            }
            self.canvas.queue_draw();
        }
    }

    pub fn refresh(&self, v: &PdfView) {
        let n = v.ed.borrow().pages();
        self.picked.borrow_mut().retain(|p| *p < n);
        self.canvas.set_content(1.0, rows(v, f64::from(self.canvas.width())).1);
        self.canvas.queue_draw();
        while let Some(r) = self.outline.row_at_index(0) {
            self.outline.remove(&r);
        }
        let bytes = v.ed.borrow().bytes().clone();
        let l = documents_core::pdf::outline(&bytes).unwrap_or_default();
        for o in l.iter().take(5000) {
            let row = gtk::Box::builder().orientation(gtk::Orientation::Horizontal).spacing(8).margin_start(o.level.min(8) as i32 * 14).build();
            let t = gtk::Label::builder().label(o.title.trim()).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).tooltip_text(o.title.trim()).build();
            t.add_css_class("name");
            if o.level > 0 {
                t.add_css_class("dim-label");
            }
            row.append(&t);
            if o.page >= 0 {
                let n = gtk::Label::new(Some(&(o.page + 1).to_string()));
                n.add_css_class("data");
                row.append(&n);
            }
            self.outline.append(&row);
        }
        self.targets.replace(l.iter().map(|o| o.page).collect());
        self.draw_marks(v);
    }

    fn draw_marks(&self, v: &PdfView) {
        while let Some(c) = self.marks.first_child() {
            self.marks.remove(&c);
        }
        let all = v.ed.borrow_mut().marks();
        let l: Vec<&AnnotInfo> = all.iter().filter(|m| !matches!(m.kind.as_str(), "Link" | "Widget" | "Popup")).collect();
        if l.is_empty() {
            self.marks.append(&empty("No marks.", "Select some text and highlight it, or put a note on a page. It shows here."));
        }
        for m in l.iter().take(1000) {
            let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
            card.add_css_class("comment-card");
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let dot = gtk::DrawingArea::builder().content_width(12).content_height(12).valign(gtk::Align::Center).accessible_role(gtk::AccessibleRole::Presentation).build();
            let c = 0xFF00_0000 | m.rgb;
            dot.set_draw_func(move |_, cr, w, h| {
                cr.color(c);
                cr.round_rect(0.0, 0.0, f64::from(w), f64::from(h), 3.0);
                let _ = cr.fill();
            });
            top.append(&dot);
            let who = if m.author.is_empty() { t(kind(m)).into_owned() } else { format!("{}, {}", t(kind(m)), m.author) };
            let who = gtk::Label::builder().label(&who).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
            who.add_css_class("name");
            top.append(&who);
            let page = gtk::Label::new(Some(&tf!("p. {n}", n = m.page + 1)));
            page.add_css_class("data");
            top.append(&page);
            card.append(&top);
            if !m.contents.trim().is_empty() {
                card.append(&gtk::Label::builder().label(m.contents.trim()).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).build());
            }
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            let add = |label: &str, f: fn(&Rc<PdfView>, &AnnotInfo)| {
                let b = gtk::Button::with_label(&t(label));
                b.add_css_class("flat");
                b.add_css_class("caption");
                let (me, m) = (v.me.clone(), (*m).clone());
                b.connect_clicked(move |_| {
                    if let Some(v) = me.upgrade() {
                        f(&v, &m);
                    }
                });
                row.append(&b);
            };
            add("Show", |v, m| {
                v.show_page(m.page, (f64::from(m.rect.1) - 0.1).max(0.0));
                v.mark.replace(Some(m.clone()));
                v.canvas.queue_draw();
            });
            add("Edit", dialogs::edit_mark);
            add("Delete", |v, m| {
                v.edit(|e| e.delete_mark(m));
            });
            card.append(&row);
            self.marks.append(&card);
        }
    }

    fn connect(&self, v: &Rc<PdfView>) {
        let (me, targets) = (v.me.clone(), self.targets.clone());
        self.outline.connect_row_activated(move |_, r| {
            let p = targets.borrow().get(r.index() as usize).copied().unwrap_or(-1);
            match me.upgrade() {
                Some(v) if p >= 0 => v.show_page(p as usize, 0.0),
                Some(v) => v.host.say("This line does not lead to a page."),
                None => {}
            }
        });
        let (me, picked, drop) = (v.me.clone(), self.picked.clone(), self.drop.clone());
        let c = self.canvas.downgrade();
        self.canvas.on_draw(move |snap, w, h| {
            let (Some(v), Some(c)) = (me.upgrade(), c.upgrade()) else { return };
            let (l, end) = rows(&v, w);
            let (_, sy) = c.scroll();
            let sf = f64::from(c.scale_factor());
            let r = |x: f64, y: f64, w: f64, h: f64| graphene::Rect::new(x as f32, y as f32, w as f32, h as f32);
            let (picked, now) = (picked.borrow(), v.page_now());
            let red = brand::color(brand::RED);
            for (i, (y, tw, th)) in l.iter().copied().enumerate().skip_while(|(_, r)| r.0 + r.2 < sy).take_while(|(_, r)| r.0 < sy + h) {
                let y = (y - sy).round();
                if picked.contains(&i) {
                    snap.append_color(&brand::color(brand::RED_WASH), &r(4.0, y - GAP / 2.0 + 1.0, w - 8.0, th + GAP - 2.0));
                }
                let (edge, by) = if i == now { (red, 3.0) } else { (brand::color(brand::RULE), 1.0) };
                snap.append_color(&edge, &r(LEFT - by, y - by, tw + 2.0 * by, th + 2.0 * by));
                snap.append_color(&gdk::RGBA::WHITE, &r(LEFT, y, tw, th));
                // One size for all windows of about this width, so a resize does not draw them all again.
                let k = (tw * sf / 40.0).ceil() * 40.0 / v.sizes.borrow()[i].0;
                let (pw, ph) = v.sizes.borrow()[i];
                let part = Part { page: i, scale: (k * 1024.0).round() as u32, x: 0, y: 0, w: (pw * k).round().clamp(1.0, 2000.0) as u16, h: (ph * k).round().clamp(1.0, 4000.0) as u16 };
                if let Some(t) = v.part(part) {
                    snap.append_scaled_texture(&t, gtk::gsk::ScalingFilter::Trilinear, &r(LEFT, y, tw, th));
                }
                let cr = snap.append_cairo(&r(0.0, y, LEFT, th.max(20.0)));
                let t = voffice_draw::fonts::layout(&(i + 1).to_string(), &voffice_draw::fonts::desc(Some("Paper Mono"), 9.0, i == now, false));
                cr.scale(1.333, 1.333);
                cr.color(0xFF00_0000 | brand::now(if i == now { brand::INK } else { brand::INK2 }));
                cr.text((LEFT - 8.0) / 1.333 - voffice_draw::fonts::size(&t).0, y / 1.333 + 1.0, &t);
            }
            if let Some(k) = drop.get() {
                let y = l.get(k).map_or(end, |r| r.0) - GAP / 2.0 - sy;
                snap.append_color(&red, &r(LEFT - 6.0, y - 1.5, w - LEFT - RIGHT + 12.0, 3.0));
            }
        });
        let me = v.me.clone();
        let c = self.canvas.downgrade();
        self.canvas.on_resize(move |w, _| {
            if let (Some(v), Some(c)) = (me.upgrade(), c.upgrade()) {
                c.set_content(1.0, rows(&v, w).1);
            }
        });

        let click = gtk::GestureClick::builder().button(0).build();
        let (me, picked, from) = (v.me.clone(), self.picked.clone(), self.from.clone());
        let c = self.canvas.downgrade();
        click.connect_pressed(move |g, _, x, y| {
            let (Some(v), Some(c)) = (me.upgrade(), c.upgrade()) else { return };
            c.grab_focus();
            let i = at(&v, &c, y) as usize;
            if i >= v.ed.borrow().pages() {
                return;
            }
            let m = g.current_event_state();
            let menu = g.current_button() == gdk::BUTTON_SECONDARY;
            {
                let mut p = picked.borrow_mut();
                if m.contains(gdk::ModifierType::SHIFT_MASK) {
                    let a = from.get();
                    *p = (a.min(i)..=a.max(i)).collect();
                } else if m.contains(gdk::ModifierType::CONTROL_MASK) {
                    // The page that shows belongs to a selection that starts with Ctrl.
                    if p.is_empty() {
                        p.insert(from.get());
                    }
                    if !p.remove(&i) {
                        p.insert(i);
                    }
                    from.set(i);
                } else if !(menu && p.contains(&i)) {
                    if !p.contains(&i) || p.len() < 2 {
                        *p = BTreeSet::from([i]);
                    }
                    from.set(i);
                }
            }
            if !m.intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK) {
                v.show_page(i, 0.0);
            }
            c.queue_draw();
            if menu {
                ui::context_menu(&c, x, y, &ui::menu(tools::PAGE));
            }
        });
        // A click on one of many selected pages, without a drag, selects only that page.
        let (me, picked) = (v.me.clone(), self.picked.clone());
        let c = self.canvas.downgrade();
        click.connect_released(move |g, _, _, y| {
            let (Some(v), Some(c)) = (me.upgrade(), c.upgrade()) else { return };
            let plain = !g.current_event_state().intersects(gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK);
            if g.current_button() == gdk::BUTTON_PRIMARY && plain {
                let i = at(&v, &c, y) as usize;
                if i < v.ed.borrow().pages() {
                    picked.replace(BTreeSet::from([i]));
                    c.queue_draw();
                }
            }
        });
        self.canvas.add_controller(click);

        let drag = gtk::GestureDrag::new();
        let (me, drop) = (v.me.clone(), self.drop.clone());
        let c = self.canvas.downgrade();
        drag.connect_drag_update(move |g, _, dy| {
            let (Some(v), Some(c), Some((_, y))) = (me.upgrade(), c.upgrade(), g.start_point()) else { return };
            if dy.abs() > 8.0 || drop.get().is_some() {
                let y = y + dy;
                if y < 24.0 || y > f64::from(c.height()) - 24.0 {
                    let (sx, sy) = c.scroll();
                    c.scroll_to(sx, sy + if y < 24.0 { -12.0 } else { 12.0 });
                }
                drop.set(Some((at(&v, &c, y).round() as usize).min(v.ed.borrow().pages())));
                c.queue_draw();
            }
        });
        let (me, drop) = (v.me.clone(), self.drop.clone());
        let c = self.canvas.downgrade();
        drag.connect_drag_end(move |g, _, _| {
            let (Some(v), Some(k)) = (me.upgrade(), drop.take()) else { return };
            g.set_state(gtk::EventSequenceState::Claimed);
            let l = v.panel.borrow().as_ref().map(|p| p.pages(&v)).unwrap_or_default();
            v.move_pages(&l, k);
            if let Some(c) = c.upgrade() {
                c.queue_draw();
            }
        });
        self.canvas.add_controller(drag);

        let k = gtk::EventControllerKey::new();
        let (me, picked, from) = (v.me.clone(), self.picked.clone(), self.from.clone());
        k.connect_key_pressed(move |_, key, _, m| {
            let Some(v) = me.upgrade() else { return false.into() };
            use gdk::Key as K;
            let (n, now) = (v.ed.borrow().pages(), v.page_now());
            let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
            let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
            let to = match key {
                K::Up | K::Left => now.saturating_sub(1),
                K::Down | K::Right => (now + 1).min(n - 1),
                K::Home => 0,
                K::End => n - 1,
                K::Delete | K::BackSpace => {
                    let _ = gtk::prelude::WidgetExt::activate_action(&v.canvas, "ed.page-delete", None);
                    return true.into();
                }
                K::a if ctrl => {
                    picked.replace((0..n).collect());
                    v.panel.borrow().iter().for_each(|p| p.redraw());
                    return true.into();
                }
                _ => return false.into(),
            };
            if ctrl && matches!(key, K::Up | K::Down) {
                let l = v.panel.borrow().as_ref().map(|p| p.pages(&v)).unwrap_or_default();
                if let (Some(a), Some(b)) = (l.first(), l.last()) {
                    v.move_pages(&l, if key == K::Up { a.saturating_sub(1) } else { (b + 2).min(n) });
                }
                return true.into();
            }
            if shift {
                let a = from.get();
                picked.replace((a.min(to)..=a.max(to)).collect());
            } else {
                picked.replace(BTreeSet::from([to]));
                from.set(to);
            }
            v.show_page(to, 0.0);
            true.into()
        });
        self.canvas.add_controller(k);
    }
}
