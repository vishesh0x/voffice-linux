//! Filling in the form fields of a PDF, in place on the page.

use crate::i18n::t;
use super::PdfView;
use crate::ui;
use documents_core::pdf_forms::FieldKind;
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

#[derive(Default)]
pub struct Fields {
    /// The box on a page that has the keyboard: its number in the list of boxes.
    pub now: Cell<Option<usize>>,
    /// The entry that is open: (the name of the field, its first value, the entry).
    open: RefCell<Option<(String, String, gtk::Widget)>>,
}

pub fn connect(v: &Rc<PdfView>) {
    let me = Rc::downgrade(v);
    v.overlay.connect_get_child_position(move |_, w| {
        let v = me.upgrade()?;
        let k = v.fields.now.get()?;
        let b = v.ed.try_borrow_mut().ok()?.form().1.get(k)?.clone();
        let p = v.page_box(b.page);
        // An entry is never lower than its text needs.
        let least = w.measure(gtk::Orientation::Vertical, -1).0;
        let h = ((f64::from(b.rect.3 - b.rect.1) * p.3).round() as i32).max(least);
        Some(gdk::Rectangle::new((p.0 + f64::from(b.rect.0) * p.2).round() as i32, (p.1 + f64::from(b.rect.1) * p.3).round() as i32, ((f64::from(b.rect.2 - b.rect.0) * p.2).round() as i32).max(24), h))
    });
}

/// Moves an open entry with its page.
pub fn place(v: &PdfView) {
    if v.fields.open.borrow().is_some() {
        v.overlay.queue_allocate();
    }
}

fn text(w: &gtk::Widget) -> String {
    if let Some(e) = w.downcast_ref::<gtk::Entry>() {
        return e.text().to_string();
    }
    w.downcast_ref::<gtk::ScrolledWindow>().and_then(|s| s.child()).and_downcast::<gtk::TextView>().map(|t| {
        let b = t.buffer();
        b.text(&b.start_iter(), &b.end_iter(), false).to_string()
    }).unwrap_or_default()
}

fn close(v: &PdfView, keep: bool) {
    let Some((name, first, w)) = v.fields.open.take() else { return };
    let now = text(&w);
    let focus = w.has_focus() || w.focus_child().is_some();
    v.overlay.remove_overlay(&w);
    if focus {
        v.canvas.grab_focus();
    }
    if keep && now != first {
        v.edit(|e| e.fill(&name, &now));
    }
}

/// Takes over what is typed in the open entry.
pub fn end(v: &PdfView) {
    close(v, true);
}

/// A click on a box, or the space key on it.
pub fn open(v: &Rc<PdfView>, field: usize, widget: usize) {
    end(v);
    let form = v.ed.borrow_mut().form();
    let (Some(f), Some(b)) = (form.0.get(field), form.1.get(widget)) else { return };
    v.fields.now.set(Some(widget));
    v.canvas.queue_draw();
    if f.read_only {
        v.host.say("This field cannot be changed.");
        return;
    }
    match f.kind {
        FieldKind::Check | FieldKind::Radio => {
            v.edit(|e| e.press(field, widget));
        }
        FieldKind::Choice => choose(v, f.name.clone(), &f.options, &f.value, widget),
        FieldKind::Text => {
            let label = if f.alt_name.is_empty() { &f.name } else { &f.alt_name };
            let size = (f64::from(b.rect.3 - b.rect.1) * v.page_box(b.page).3 * 0.6).clamp(9.0, 18.0);
            let me = v.me.clone();
            let keys = move |multi: bool| {
                let k = gtk::EventControllerKey::new();
                k.set_propagation_phase(gtk::PropagationPhase::Capture);
                let me = me.clone();
                k.connect_key_pressed(move |_, key, _, m| {
                    let Some(v) = me.upgrade() else { return glib::Propagation::Proceed };
                    use gdk::Key as K;
                    match key {
                        K::Tab | K::KP_Tab | K::ISO_Left_Tab => {
                            next(&v, key != K::ISO_Left_Tab && !m.contains(gdk::ModifierType::SHIFT_MASK));
                        }
                        K::Return | K::KP_Enter if !multi || m.contains(gdk::ModifierType::CONTROL_MASK) => end(&v),
                        K::Escape => close(&v, false),
                        _ => return glib::Propagation::Proceed,
                    }
                    glib::Propagation::Stop
                });
                k
            };
            let w: gtk::Widget = if f.multiline {
                let t = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).left_margin(4).right_margin(4).top_margin(2).accepts_tab(false).build();
                t.buffer().set_text(&f.value);
                t.add_controller(keys(true));
                ui::name(&t, label);
                gtk::ScrolledWindow::builder().child(&t).build().upcast()
            } else {
                let e = gtk::Entry::builder().text(&f.value).width_chars(1).build();
                if !f.date_format.is_empty() {
                    e.set_placeholder_text(Some(&f.date_format));
                }
                e.add_controller(keys(false));
                ui::name(&e, label);
                e.upcast()
            };
            w.add_css_class("pdf-field");
            w.add_css_class(match size as i32 {
                0..=10 => "pdf-field-s",
                11..=14 => "pdf-field-m",
                _ => "pdf-field-l",
            });
            v.fields.open.replace(Some((f.name.clone(), f.value.clone(), w.clone())));
            v.overlay.add_overlay(&w);
            if let Some(s) = w.downcast_ref::<gtk::ScrolledWindow>() {
                s.child().map(|c| c.grab_focus());
            } else {
                w.grab_focus();
            }
        }
    }
}

fn choose(v: &Rc<PdfView>, name: String, options: &[String], value: &str, widget: usize) {
    let b = v.ed.borrow_mut().form().1[widget].clone();
    let p = v.page_box(b.page);
    let pop = gtk::Popover::builder().has_arrow(false).position(gtk::PositionType::Bottom).build();
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
    ui::name(&list, "Choices");
    for o in options {
        let l = gtk::Label::builder().label(o).xalign(0.0).margin_start(6).margin_end(6).margin_top(4).margin_bottom(4).build();
        list.append(&l);
        if o == value {
            list.select_row(l.parent().and_downcast_ref::<gtk::ListBoxRow>());
        }
    }
    pop.set_child(Some(&gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).propagate_natural_width(true).max_content_height(280).build()));
    pop.set_parent(&v.canvas);
    pop.set_pointing_to(Some(&gdk::Rectangle::new((p.0 + f64::from(b.rect.0) * p.2) as i32, (p.1 + f64::from(b.rect.1) * p.3) as i32, (f64::from(b.rect.2 - b.rect.0) * p.2) as i32, (f64::from(b.rect.3 - b.rect.1) * p.3) as i32)));
    let (me, options, p) = (v.me.clone(), options.to_vec(), pop.clone());
    list.connect_row_activated(move |_, r| {
        p.popdown();
        if let (Some(v), Some(o)) = (me.upgrade(), options.get(r.index() as usize)) {
            v.edit(|e| e.fill(&name, o));
            v.canvas.grab_focus();
        }
    });
    pop.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    pop.popup();
    if let Some(r) = list.selected_row() {
        r.grab_focus();
    }
}

/// The next box in the order of the pages, or the one before. False leaves the page.
pub fn next(v: &Rc<PdfView>, forward: bool) -> bool {
    let form = v.ed.borrow_mut().form();
    let mut l: Vec<usize> = (0..form.1.len()).filter(|k| form.0.iter().any(|f| f.name == form.1[*k].field && !f.read_only)).collect();
    // From top to bottom, and from left to right on one line.
    l.sort_by_key(|k| {
        let w = &form.1[*k];
        (w.page, (w.rect.1 * 80.0) as i32, (w.rect.0 * 1000.0) as i32)
    });
    let was = v.fields.now.get().filter(|_| v.fields.open.borrow().is_some() || v.canvas.has_focus());
    end(v);
    let at = was.and_then(|w| l.iter().position(|k| *k == w));
    let to = match (at, forward) {
        (Some(i), true) => i.checked_add(1).filter(|i| *i < l.len()),
        (Some(i), false) => i.checked_sub(1),
        (None, true) => {
            let p = v.page_now();
            l.iter().position(|k| form.1[*k].page >= p)
        }
        (None, false) => None,
    };
    v.fields.now.set(to.map(|i| l[i]));
    let Some(k) = to.map(|i| l[i]) else {
        v.canvas.queue_draw();
        return false;
    };
    let w = &form.1[k];
    let Some(i) = form.0.iter().position(|f| f.name == w.field) else { return false };
    let f = &form.0[i];
    v.reveal_box(w.page, w.rect);
    let kind = match f.kind {
        FieldKind::Text => "text field",
        FieldKind::Check => if f.value == "true" { "check box, on" } else { "check box, off" },
        FieldKind::Radio => if f.value == w.on { "radio button, on" } else { "radio button, off" },
        FieldKind::Choice => "list of choices",
    };
    v.canvas.announce(&format!("{}, {}", if f.alt_name.is_empty() { &f.name } else { &f.alt_name }, t(kind)), gtk::AccessibleAnnouncementPriority::Medium);
    if f.kind == FieldKind::Text {
        open(v, i, k);
    }
    true
}

/// Space or Enter on a check box, a radio button or a list.
pub fn key(v: &Rc<PdfView>) -> bool {
    let Some(k) = v.fields.now.get() else { return false };
    let form = v.ed.borrow_mut().form();
    let Some(i) = form.1.get(k).and_then(|w| form.0.iter().position(|f| f.name == w.field)) else { return false };
    open(v, i, k);
    true
}
