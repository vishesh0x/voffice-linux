//! The page of a filter arrow: sort, search, and which values show.

use crate::tf;
use crate::i18n::t;
use super::SheetView;
use crate::ui;
use gtk::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;

/// Shows a page beside a cell.
pub fn pop(v: &SheetView, r: u32, c: u32, child: &impl IsA<gtk::Widget>) -> gtk::Popover {
    let b = {
        let e = v.ed.borrow();
        let a = e.area(r, c);
        v.part().rect(&v.grid(), e.sheet(), a.r1, a.c1, a.r2, a.c2)
    };
    let p = gtk::Popover::builder().child(child).position(gtk::PositionType::Bottom).build();
    p.set_parent(&v.canvas);
    p.set_pointing_to(Some(&gtk::gdk::Rectangle::new((b.0 + b.2 - 10.0) as i32, b.1 as i32, 8, b.3 as i32)));
    let me = v.me.clone();
    p.connect_closed(move |p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
        if let Some(v) = me.upgrade() {
            v.canvas.grab_focus();
        }
    });
    p.popup();
    p
}

pub fn open(v: &Rc<SheetView>, c: u32) {
    let (row, values) = {
        let e = v.ed.borrow();
        let Some(f) = &e.sheet().filter else { return };
        (f.row, e.filter_values(c))
    };
    let on: Rc<RefCell<Vec<(String, usize, bool)>>> = Rc::new(RefCell::new(values));
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).width_request(240).build();
    let up = ui::text_button("Sort A to Z", "Smallest first", "");
    let down = ui::text_button("Sort Z to A", "Largest first", "");
    for b in [&up, &down] {
        b.child().and_downcast::<gtk::Label>().inspect(|l| l.set_xalign(0.0));
        col.append(b);
    }
    let find = gtk::SearchEntry::builder().placeholder_text(&*t("Find a value")).build();
    ui::name(&find, "Find a value");
    col.append(&find);
    let all = gtk::CheckButton::with_label(&t("All values"));
    col.append(&all);
    let list = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&gtk::ScrolledWindow::builder().child(&list).min_content_height(180).max_content_height(260).hscrollbar_policy(gtk::PolicyType::Never).build());
    let more = gtk::Label::builder().xalign(0.0).build();
    more.add_css_class("words");
    col.append(&more);
    let row_b = gtk::Box::builder().spacing(6).homogeneous(true).build();
    let clear = gtk::Button::with_label(&t("Clear"));
    let ok = gtk::Button::with_label(&t("Apply"));
    ok.add_css_class("suggested-action");
    row_b.append(&clear);
    row_b.append(&ok);
    col.append(&row_b);

    let busy = Rc::new(std::cell::Cell::new(false));
    let show_all = {
        let (all, on, busy) = (all.clone(), on.clone(), busy.clone());
        Rc::new(move || {
            let n = on.borrow().iter().filter(|x| x.2).count();
            busy.set(true);
            all.set_inconsistent(n > 0 && n < on.borrow().len());
            all.set_active(n > 0 && n == on.borrow().len());
            busy.set(false);
        })
    };
    let fill = {
        let (list, on, find, more, show_all) = (list.clone(), on.clone(), find.clone(), more.clone(), show_all.clone());
        Rc::new(move || {
            while let Some(c) = list.first_child() {
                list.remove(&c);
            }
            let q = find.text().to_lowercase();
            let hits: Vec<usize> = on.borrow().iter().enumerate().filter(|(_, x)| q.is_empty() || x.0.to_lowercase().contains(&q)).map(|x| x.0).collect();
            for i in hits.iter().take(300) {
                let (t, n, k) = on.borrow()[*i].clone();
                let l = gtk::Label::builder().label(format!("{}  ({n})", if t.is_empty() { crate::i18n::t("Empty") } else { t.as_str().into() })).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(30).xalign(0.0).build();
                let b = gtk::CheckButton::builder().active(k).child(&l).build();
                ui::name(&b, if t.is_empty() { "Empty" } else { &t });
                let (on, i, show_all) = (on.clone(), *i, show_all.clone());
                b.connect_toggled(move |b| {
                    on.borrow_mut()[i].2 = b.is_active();
                    show_all();
                });
                list.append(&b);
            }
            more.set_visible(hits.len() > 300);
            more.set_text(&tf!("{a} more. Search to find them.", a = hits.len().saturating_sub(300)));
            show_all();
        })
    };
    fill();
    let f = fill.clone();
    find.connect_search_changed(move |_| f());
    {
        let (on, fill, busy) = (on.clone(), fill.clone(), busy.clone());
        all.connect_toggled(move |a| {
            if !busy.get() {
                let k = a.is_active();
                on.borrow_mut().iter_mut().for_each(|x| x.2 = k);
                fill();
            }
        });
    }
    let p = pop(v, row, c, &col);
    let sort = |b: &gtk::Button, up: bool| {
        let (me, p) = (v.me.clone(), p.clone());
        b.connect_clicked(move |_| {
            p.popdown();
            if let Some(v) = me.upgrade() {
                let g = {
                    let e = v.ed.borrow();
                    let s = e.sheet();
                    let Some(f) = &s.filter else { return };
                    documents_core::edit::sheet::Range { r1: f.row, c1: f.c1, r2: s.rows().max(1) - 1, c2: f.c2 }
                };
                super::commands::sort(&v, g, true, c, up);
            }
        });
    };
    sort(&up, true);
    sort(&down, false);
    let set = |b: &gtk::Button, all: bool| {
        let (me, p, on, find) = (v.me.clone(), p.clone(), on.clone(), find.clone());
        b.connect_clicked(move |_| {
            p.popdown();
            let Some(v) = me.upgrade() else { return };
            let q = find.text().to_lowercase();
            let l = on.borrow();
            // With a search, only the found values stay in the choice.
            let keep: Vec<String> = l.iter().filter(|x| x.2 && (q.is_empty() || x.0.to_lowercase().contains(&q))).map(|x| x.0.clone()).collect();
            let every = all || keep.len() == l.len();
            if !every && keep.is_empty() {
                v.host.say("Pick one value or more.");
                return;
            }
            v.edit(|e| e.set_filter(c, (!every).then_some(keep)));
            let (n, of) = {
                let e = v.ed.borrow();
                let s = e.sheet();
                ((row + 1..s.rows()).filter(|r| s.row_visible(*r)).count(), s.rows().saturating_sub(row + 1))
            };
            v.host.say(&tf!("{n} of {of} rows show.", n = n, of = of));
        });
    };
    set(&clear, true);
    set(&ok, false);
    let ok2 = ok.clone();
    find.connect_activate(move |_| ok2.emit_clicked());
    find.grab_focus();
}
