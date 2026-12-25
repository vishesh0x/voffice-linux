//! The row of sheet names under the grid.

use voffice_draw::ink::Ink;
use super::SheetView;
use crate::{brand, ui};
use gtk::prelude::*;
use gtk::gdk;
use std::cell::RefCell;

pub struct Tabs {
    pub root: gtk::Box,
    row: gtk::Box,
    scroll: gtk::ScrolledWindow,
    shown: RefCell<Vec<(usize, String, u32, bool)>>,
}

impl Tabs {
    pub fn new() -> Tabs {
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        root.add_css_class("sheet-tabs");
        root.append(&ui::icon_button("list-add-symbolic", "New sheet (Shift+F11)", "ed.sheet-add"));
        let row = gtk::Box::builder().orientation(gtk::Orientation::Horizontal).accessible_role(gtk::AccessibleRole::TabList).build();
        ui::name(&row, "Sheets");
        let scroll = gtk::ScrolledWindow::builder().child(&row).vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).hexpand(true).build();
        root.append(&scroll);
        Tabs { root, row, scroll, shown: Default::default() }
    }

    pub fn sync(&self, v: &SheetView) {
        let now: Vec<(usize, String, u32, bool)> = {
            let e = v.ed.borrow();
            e.wb.book.sheets.iter().enumerate().filter(|s| !s.1.hidden).map(|(i, s)| (i, s.name.clone(), s.tab_color, i == e.wb.current)).collect()
        };
        if *self.shown.borrow() == now {
            return;
        }
        while let Some(c) = self.row.first_child() {
            self.row.remove(&c);
        }
        for (i, name, color, on) in &now {
            let label = gtk::Label::builder().label(name).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(24).build();
            let inner = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            // The colour of the tab is a little square, because the line under a tab means "this sheet".
            if *color != 0 {
                let c = brand::rgba(*color | 0xFF00_0000);
                let a = gtk::DrawingArea::builder().content_width(9).content_height(9).valign(gtk::Align::Center).accessible_role(gtk::AccessibleRole::Presentation).build();
                a.set_draw_func(move |_, cr, w, h| {
                    cr.set_source_rgb(c.red().into(), c.green().into(), c.blue().into());
                    cr.round_rect(0.0, 0.0, f64::from(w), f64::from(h), 2.0);
                    let _ = cr.fill();
                });
                inner.append(&a);
            }
            inner.append(&label);
            let b = gtk::Button::builder().child(&inner).focus_on_click(false).accessible_role(gtk::AccessibleRole::Tab).build();
            b.update_state(&[gtk::accessible::State::Selected(Some(*on))]);
            ui::name(&b, name);
            b.add_css_class("flat");
            b.add_css_class("sheet-tab");
            if *on {
                b.add_css_class("current");
            }
            let (me, i) = (v.me.clone(), *i);
            b.connect_clicked(move |_| {
                if let Some(v) = me.upgrade() {
                    if !super::typing::formula_open(&v) && !super::typing::end(&v) {
                        return;
                    }
                    v.show_sheet(i);
                }
            });
            let g = gtk::GestureClick::builder().button(0).build();
            let (me, w) = (v.me.clone(), b.clone());
            g.connect_pressed(move |g, n, x, y| {
                let Some(v) = me.upgrade() else { return };
                if g.current_button() == gdk::BUTTON_SECONDARY {
                    if !super::typing::end(&v) {
                        return;
                    }
                    v.show_sheet(i);
                    menu(&v, &w, x, y);
                } else if n == 2 {
                    super::dialogs::rename(&v);
                }
            });
            b.add_controller(g);
            // Shift+F10 or the menu key opens the same menu.
            let k = gtk::EventControllerKey::new();
            let (me, w) = (v.me.clone(), b.clone());
            k.connect_key_pressed(move |_, key, _, m| {
                let hit = key == gdk::Key::Menu || (key == gdk::Key::F10 && m.contains(gdk::ModifierType::SHIFT_MASK));
                if let Some(v) = me.upgrade().filter(|_| hit) {
                    v.show_sheet(i);
                    menu(&v, &w, 8.0, 8.0);
                }
                hit.into()
            });
            b.add_controller(k);
            self.row.append(&b);
            if *on {
                let (s, b) = (self.scroll.clone(), b.clone());
                gtk::glib::idle_add_local_once(move || {
                    if let Some(r) = b.compute_bounds(&s) {
                        let a = s.hadjustment();
                        let x = a.value() + f64::from(r.x());
                        a.clamp_page(x - 20.0, x + f64::from(r.width()) + 20.0);
                    }
                });
            }
        }
        self.shown.replace(now);
    }
}

fn menu(v: &SheetView, at: &gtk::Button, x: f64, y: f64) {
    // The row is made new when a sheet changes, so the menu belongs to the window of the grid.
    let p = at.compute_point(&v.canvas, &gtk::graphene::Point::new(x as f32, y as f32));
    let (x, y) = p.map_or((x, y), |p| (f64::from(p.x()), f64::from(p.y())));
    ui::context_menu(&v.canvas, x, y.min(f64::from(v.canvas.height())), &ui::menu(super::tools::SHEET));
}
