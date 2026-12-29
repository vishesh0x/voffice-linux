//! The questions that the slides view asks.

use crate::tf;
use crate::i18n::t;
use super::DeckView;
use crate::ui::{self, Field};
use adw::prelude::*;
use documents_core::edit::deck::Touch;
use documents_core::slides::arrange::Rect;
use documents_core::slides::fx::{effect_count, Anim, Dir, EffectClass, Transition, TransitionKind, Trigger};
use documents_core::slides::model::{Deck, SCrop};
use documents_core::slides::style::Fill;
use documents_core::slides::{size as sizes, theme as themes};
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;

fn go(f: impl std::future::Future<Output = ()> + 'static) {
    glib::spawn_future_local(f);
}

fn words(l: &[&str]) -> Vec<String> {
    l.iter().map(|s| s.to_string()).collect()
}

fn pick(t: &str) -> usize {
    t.parse().unwrap_or(0)
}

fn one(v: &DeckView) -> Option<i32> {
    v.ed.borrow().selected.first().copied()
}

pub fn picture(v: &Rc<DeckView>, replace: bool) {
    let v = v.clone();
    go(async move {
        let Some(b) = ui::pick_picture(v.host.window().map(|w| w.upcast())).await else { return };
        match (replace, one(&v)) {
            (true, Some(id)) => match v.image_input(b) {
                Some(i) => {
                    v.edit(|e| e.step(0, Touch::Slide, |e, k| e.replace_picture(k as i32, id, &i)));
                }
                None => v.host.say("Voffice cannot read this picture."),
            },
            _ => v.insert_picture(b),
        }
    });
}

pub fn save_picture(v: &Rc<DeckView>) {
    let Some(id) = one(v) else { return };
    let data = {
        let mut e = v.ed.borrow_mut();
        let l = e.shapes_of(id);
        l.into_iter().find_map(|k| e.this().shapes[k].image.as_ref().map(|i| i.bytes.clone()))
    };
    let Some(data) = data else { return };
    let v = v.clone();
    go(async move {
        let ext = if data.starts_with(&[0xFF, 0xD8]) { "jpg" } else if data.starts_with(b"GIF") { "gif" } else { "png" };
        ui::save_bytes(v.host.window().map(|w| w.upcast()), &format!("Picture.{ext}"), data, &v.host).await;
    });
}

pub fn crop(v: &Rc<DeckView>) {
    let Some(id) = one(v) else { return };
    let v = v.clone();
    go(async move {
        let c = v.ed.borrow_mut().object(id).and_then(|o| o.crop).unwrap_or_default();
        let f = |t, x: f32| Field::Number(t, f64::from(x * 100.0).round(), 0.0, 95.0, 0);
        let l = [f("Cut from the left, %", c.left), f("Cut from the right, %", c.right), f("Cut from the top, %", c.top), f("Cut from the bottom, %", c.bottom)];
        let Some(a) = ui::form(&v.canvas, "Crop the picture", "The cut parts stay in the file, so you can bring them back.", &l, "Crop").await else { return };
        let n = |i: usize| a[i].parse::<f32>().unwrap_or(0.0) / 100.0;
        let c = SCrop { left: n(0), right: n(1), top: n(2), bottom: n(3) };
        if c.left + c.right > 0.95 || c.top + c.bottom > 0.95 {
            v.host.say("That leaves nothing of the picture.");
            return;
        }
        v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_crop(i as i32, id, (!c.is_empty()).then_some(c))));
    });
}

pub fn place(v: &Rc<DeckView>) {
    let Some(id) = one(v) else { return };
    let v = v.clone();
    go(async move {
        let Some(o) = v.ed.borrow_mut().object(id) else { return };
        let (w, h) = v.size();
        // Centimetres, as the ruler of a person in most countries.
        let cm = |x: f32, of: f64| (f64::from(x) * of / 72.0 * 2.54 * 100.0).round() / 100.0;
        let l = [
            Field::Number("From the left, cm", cm(o.x, w), -200.0, 200.0, 2),
            Field::Number("From the top, cm", cm(o.y, h), -200.0, 200.0, 2),
            Field::Number("Width, cm", cm(o.w, w), 0.0, 200.0, 2),
            Field::Number("Height, cm", cm(o.h, h), 0.0, 200.0, 2),
            Field::Number("Turn, degrees", f64::from(o.rotation).round(), -360.0, 360.0, 0),
        ];
        let Some(a) = ui::form(&v.canvas, "Place and size", "", &l, "Apply").await else { return };
        let n = |i: usize, of: f64| (a[i].parse::<f64>().unwrap_or(0.0) / 2.54 * 72.0 / of) as f32;
        let r = Rect::new(n(0, w), n(1, h), n(2, w).max(0.0005), n(3, h).max(0.0005));
        let turn = a[4].parse::<f32>().unwrap_or(0.0).rem_euclid(360.0);
        v.edit(|e| {
            e.step(0, Touch::Slide, |e, i| {
                e.update_object(i as i32, id, r.x, r.y, r.w, r.h, None);
                e.set_rotation(i as i32, id, turn);
            })
        });
    });
}

pub fn link(v: &Rc<DeckView>) {
    let Some(id) = one(v) else {
        v.host.say("Select the object for the link first.");
        return;
    };
    let v = v.clone();
    go(async move {
        let old = v.ed.borrow_mut().object(id).and_then(|o| o.link).unwrap_or_default();
        let Some(a) = ui::ask(&v.canvas, "Link", "A click on this object in the show opens the address. Leave it empty to remove the link.", &[("Address", &old)], "Apply").await else { return };
        let url = crate::word::clean_link(&a[0]);
        v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_link(i as i32, id, url.as_deref())));
    });
}

pub fn alt(v: &Rc<DeckView>) {
    let Some(id) = one(v) else { return };
    let v = v.clone();
    go(async move {
        let old = v.ed.borrow_mut().object(id).and_then(|o| o.alt_text).unwrap_or_default();
        if let Some(t) = ui::ask_words(&v.canvas, "What does it show?", &old, "Save").await {
            let t = t.trim().to_string();
            v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_alt_text(i as i32, id, Some(t.as_str()).filter(|t| !t.is_empty()))));
        }
    });
}

pub fn gradient(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        const L: [(&str, u32, u32); 7] = [
            ("Vermilion to peach", 0xFFC4_421A, 0xFFFF_B089),
            ("Blue to sky", 0xFF2B_5BA6, 0xFFA9_CBF2),
            ("Green to mint", 0xFF2B_7148, 0xFFB9_E2C6),
            ("Purple to pink", 0xFF5B_3A8E, 0xFFF0_B6D5),
            ("Ink to grey", 0xFF1A_1917, 0xFFA3_9E93),
            ("Gold to cream", 0xFFB8_7A0A, 0xFFFF_EDBE),
            ("Night to teal", 0xFF10_2A43, 0xFF2C_B1BC),
        ];
        let l = [
            Field::Pick("Colours", L.iter().map(|x| x.0.to_string()).collect(), 0),
            Field::Pick("Direction", words(&["Left to right", "Top to bottom", "Corner to corner", "From the centre"]), 0),
            Field::Switch("Turn the colours around", false),
        ];
        let Some(a) = ui::form(&v.canvas, "Colour gradient", "", &l, "Apply").await else { return };
        let (_, mut x, mut y) = L[pick(&a[0]).min(L.len() - 1)];
        if a[2] == "1" {
            std::mem::swap(&mut x, &mut y);
        }
        let stops = vec![(0.0, x), (1.0, y)];
        let f = match pick(&a[1]) {
            3 => Fill::Radial { stops, center: (0.5, 0.5) },
            k => Fill::Linear { angle_deg: [0.0, 90.0, 45.0][k.min(2)], stops },
        };
        v.edit(|e| e.style(0, |s| s.fill = Some(f.clone())));
    });
}

/// A page with cells to type in.
struct Cells {
    grid: gtk::Grid,
    cells: RefCell<Vec<Vec<gtk::Entry>>>,
}

impl Cells {
    fn new(rows: &[Vec<String>]) -> Rc<Cells> {
        let c = Rc::new(Cells { grid: gtk::Grid::builder().row_spacing(2).column_spacing(2).build(), cells: Default::default() });
        c.fill(rows);
        c
    }

    fn fill(&self, rows: &[Vec<String>]) {
        while let Some(w) = self.grid.first_child() {
            self.grid.remove(&w);
        }
        let mut out = Vec::new();
        for (r, l) in rows.iter().enumerate() {
            let mut line = Vec::new();
            for (c, t) in l.iter().enumerate() {
                let e = gtk::Entry::builder().text(t.replace('\n', " ⏎ ")).width_chars(12).hexpand(true).build();
                ui::name(&e, &tf!("Row {a}, column {b}", a = r + 1, b = c + 1));
                self.grid.attach(&e, c as i32, r as i32, 1, 1);
                line.push(e);
            }
            out.push(line);
        }
        self.cells.replace(out);
    }

    fn read(&self) -> Vec<Vec<String>> {
        self.cells.borrow().iter().map(|r| r.iter().map(|e| e.text().replace(" ⏎ ", "\n")).collect()).collect()
    }

    /// Where the caret is.
    fn at(&self) -> (usize, usize) {
        let c = self.cells.borrow();
        for (r, l) in c.iter().enumerate() {
            for (k, e) in l.iter().enumerate() {
                if e.delegate().is_some_and(|d| d.has_focus()) {
                    return (r, k);
                }
            }
        }
        (c.len().saturating_sub(1), c.first().map_or(0, |l| l.len().saturating_sub(1)))
    }

    fn change(&self, f: impl FnOnce(&mut Vec<Vec<String>>, (usize, usize))) {
        let at = self.at();
        let mut l = self.read();
        f(&mut l, at);
        if !l.is_empty() && !l[0].is_empty() {
            self.fill(&l);
            if let Some(e) = self.cells.borrow().get(at.0.min(l.len() - 1)).and_then(|r| r.get(at.1.min(l[0].len() - 1))) {
                e.grab_focus();
            }
        }
    }
}

/// A dialog with cells, buttons for rows and columns, and rows of its own at the top.
async fn cells_dialog(parent: &impl IsA<gtk::Widget>, title: &str, top: Option<&gtk::Widget>, rows: &[Vec<String>], ok: &str) -> Option<Vec<Vec<String>>> {
    let c = Cells::new(rows);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 8);
    if let Some(t) = top {
        col.append(t);
    }
    let tools = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    let add = |label: &str, f: Rc<dyn Fn(&mut Vec<Vec<String>>, (usize, usize))>| {
        let b = ui::text_button(label, label, "");
        let c = c.clone();
        b.connect_clicked(move |_| c.change(|l, at| f(l, at)));
        tools.append(&b);
    };
    add("Add row", Rc::new(|l, at| {
        let n = l[0].len();
        l.insert(at.0 + 1, vec![String::new(); n]);
    }));
    add("Add column", Rc::new(|l, at| l.iter_mut().for_each(|r| r.insert(at.1 + 1, String::new()))));
    add("Delete row", Rc::new(|l, at| {
        if l.len() > 1 {
            l.remove(at.0);
        }
    }));
    add("Delete column", Rc::new(|l, at| {
        if l[0].len() > 1 {
            l.iter_mut().for_each(|r| _ = r.remove(at.1));
        }
    }));
    col.append(&tools);
    col.append(&gtk::ScrolledWindow::builder().child(&c.grid).min_content_height(220).min_content_width(260).propagate_natural_height(true).max_content_height(420).build());
    let d = adw::AlertDialog::builder().heading(&*t(title)).close_response("cancel").build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t(ok))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    d.set_extra_child(Some(&col));
    let r = d.choose_future(Some(parent)).await;
    (r == "ok").then(|| c.read())
}

pub fn table(v: &Rc<DeckView>, id: i32) {
    let v = v.clone();
    go(async move {
        let (cells, merged) = {
            let mut e = v.ed.borrow_mut();
            let i = e.slide() as i32;
            (e.file().editor().table_cells(i, id), e.file().editor().table_has_merged_cells(i, id))
        };
        let Some(cells) = cells.filter(|c| !c.is_empty()) else { return };
        let Some(new) = cells_dialog(&v.canvas, "Table", None, &cells, "Save").await else { return };
        if new == cells {
            return;
        }
        if merged && (new.len() != cells.len() || new[0].len() != cells[0].len()) {
            v.host.say("This table has merged cells, so its rows and columns cannot change here.");
            return;
        }
        v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_table(i as i32, id, &new)));
    });
}

type Numbers = (Vec<String>, Vec<(String, Vec<f64>)>);

fn chart_cells(c: &Numbers) -> Vec<Vec<String>> {
    let mut l = vec![std::iter::once(String::new()).chain(c.1.iter().map(|s| s.0.clone())).collect::<Vec<_>>()];
    for (i, t) in c.0.iter().enumerate() {
        l.push(std::iter::once(t.clone()).chain(c.1.iter().map(|s| s.1.get(i).filter(|n| n.is_finite()).map_or(String::new(), |n| documents_core::numfmt::fmt(*n)))).collect());
    }
    l
}

fn chart_numbers(l: &[Vec<String>]) -> Numbers {
    let cats = l.iter().skip(1).map(|r| r[0].clone()).collect();
    let n = l.first().map_or(1, Vec::len);
    let series = (1..n).map(|c| (l[0][c].clone(), l.iter().skip(1).map(|r| r[c].trim().replace(',', "").parse().unwrap_or(0.0)).collect())).collect();
    (cats, series)
}

pub fn new_chart(v: &Rc<DeckView>, kind: i32) {
    let v = v.clone();
    go(async move {
        let sample: Numbers = (words(&["Spring", "Summer", "Autumn", "Winter"]), vec![("This year".into(), vec![4.0, 7.0, 5.0, 9.0]), ("Last year".into(), vec![3.0, 5.0, 6.0, 6.0])]);
        let sample = if kind == 3 { (sample.0, sample.1.into_iter().take(1).collect()) } else { sample };
        let title = adw::EntryRow::builder().title(&*t("Title")).build();
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        list.append(&title);
        let Some(l) = cells_dialog(&v.canvas, "New chart", Some(list.upcast_ref()), &chart_cells(&sample), "Add").await else { return };
        let (c, s) = chart_numbers(&l);
        v.edit(|e| e.add_chart(kind, &c, &s, title.text().trim()));
    });
}

pub fn chart(v: &Rc<DeckView>, id: Option<i32>) {
    let Some(id) = id else { return };
    let v = v.clone();
    go(async move {
        let old = {
            let mut e = v.ed.borrow_mut();
            let i = e.slide() as i32;
            e.file().editor().chart_of(i, id)
        };
        let Some(old) = old else {
            v.host.say("Voffice shows this chart, but it cannot change its numbers.");
            return;
        };
        let title = adw::EntryRow::builder().title(&*t("Title")).text(&old.title).build();
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        list.append(&title);
        let Some(l) = cells_dialog(&v.canvas, "Chart", Some(list.upcast_ref()), &chart_cells(&(old.categories.clone(), old.series.clone())), "Save").await else { return };
        let (c, s) = chart_numbers(&l);
        let t = title.text().trim().to_string();
        if !v.edit(|e| e.step(0, Touch::Slide, |e, i| e.update_chart(i as i32, id, &c, &s, &t))) {
            v.host.say("Voffice cannot change this chart.");
        }
    });
}

// ---------------------------------------------------------------- the slide

/// A layout that a person picks.
#[derive(Clone)]
pub enum Layout {
    /// One of the file, by its part.
    Own(String),
    /// One that Voffice brings.
    Usual(u32),
}

/// An empty slide of each layout of the file, with its name and part. Files with only empty paper have none to offer.
fn own_layouts(v: &DeckView) -> (Vec<(String, String)>, Deck) {
    let mut e = v.ed.borrow_mut();
    let own = e.own_layouts();
    if !own.iter().any(|l| l.boxes.iter().any(|b| matches!(b.0.as_str(), "title" | "ctrTitle"))) {
        return Default::default();
    }
    let n = e.deck().slides.len();
    // The slides are made in a copy of the file, which then keeps only them.
    let mut copy = e.file().copy();
    let made: Vec<(String, String)> = {
        let ed = copy.editor();
        ed.set_exact(true);
        let mut at = n as i32 - 1;
        let made = own.into_iter().filter(|l| ed.add_slide_of(at, &l.part) && { at += 1; true }).map(|l| (l.name, l.part)).collect();
        (0..n).for_each(|_| ed.delete(0));
        made
    };
    (made, copy.deck())
}

/// The layouts as small pictures: those of the file, or the usual ones as sketches. `f` gets the one that the person picks.
pub fn layout_cards(v: &DeckView, f: impl Fn(Layout) + Clone + 'static) -> gtk::Widget {
    let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(3).min_children_per_line(2).row_spacing(8).column_spacing(8).margin_start(10).margin_end(10).margin_top(10).margin_bottom(10).homogeneous(true).build();
    let card = |name: &str, area: gtk::DrawingArea, pick: Layout| {
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        col.append(&area);
        let l = gtk::Label::builder().label(name).wrap(true).justify(gtk::Justification::Center).max_width_chars(14).build();
        l.add_css_class("caption");
        col.append(&l);
        let b = gtk::Button::builder().child(&col).focus_on_click(false).build();
        b.add_css_class("flat");
        b.update_property(&[gtk::accessible::Property::Label(name)]);
        let f = f.clone();
        b.connect_clicked(move |_| f(pick.clone()));
        flow.append(&gtk::FlowBoxChild::builder().child(&b).focusable(false).build());
    };
    let area = |w: i32, h: i32| gtk::DrawingArea::builder().content_width(w).content_height(h).halign(gtk::Align::Center).accessible_role(gtk::AccessibleRole::Presentation).build();
    let (own, deck) = own_layouts(v);
    if own.is_empty() {
        for (name, id) in super::tools::LAYOUTS {
            let a = area(112, 63);
            a.set_draw_func(move |_, cr, w, h| sketch(cr, id, f64::from(w), f64::from(h)));
            card(&t(name), a, Layout::Usual(id));
        }
        return flow.upcast();
    }
    let deck = Rc::new(deck);
    let high = (136.0 * deck.h_pt / deck.w_pt.max(1.0)).round().clamp(40.0, 240.0) as i32;
    for (i, (name, part)) in own.into_iter().enumerate() {
        let (a, deck) = (area(136, high), deck.clone());
        a.set_draw_func(move |_, cr, w, h| {
            if let Some(s) = deck.slides.get(i) {
                super::places::small(cr, &deck, s, f64::from(w), f64::from(h));
            }
        });
        card(&name, a, Layout::Own(part));
    }
    let win = gtk::ScrolledWindow::builder().child(&flow).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).propagate_natural_width(true).max_content_height(460).build();
    win.upcast()
}

/// A slide with bars for the title, lines for the text and hills for a picture.
fn sketch(cr: &gtk::cairo::Context, layout: u32, w: f64, h: f64) {
    use documents_core::slides::layout::{boxes, Role};
    use voffice_draw::ink::Ink;
    let line = 0xFFB9_B2A6;
    cr.fill_rect(0.0, 0.0, w, h, 0xFFFF_FFFF);
    cr.frame_rect(0.5, 0.5, w - 1.0, h - 1.0, 1.0, line);
    for b in boxes(layout) {
        let (x, y, bw, bh) = (f64::from(b.x) * w, f64::from(b.y) * h, f64::from(b.w) * w, f64::from(b.h) * h);
        let bar = |cr: &gtk::cairo::Context, part: f64, y: f64, tall: f64, color: u32| {
            let n = bw * part;
            cr.fill_rect(if b.center { x + (bw - n) / 2.0 } else { x }, y, n, tall, color);
        };
        match b.role {
            Role::Title => bar(cr, 0.7, y + bh / 2.0 - 2.5, 5.0, 0xFF00_0000 | crate::brand::RED.0),
            Role::Subtitle if b.center || bh < 12.0 => bar(cr, 0.6, y + bh / 2.0 - 1.0, 2.0, line),
            Role::Heading1 | Role::Heading2 => bar(cr, 0.7, y + bh / 2.0 - 1.0, 3.0, 0xFF5C_5850),
            Role::Picture => {
                cr.fill_rect(x, y, bw, bh, 0xFFE7_E3DA);
                cr.color(line);
                cr.move_to(x + 4.0, y + bh - 3.0);
                for (px, py) in [(0.35, 0.35), (0.55, 0.65), (0.7, 0.45), (0.95, 0.92)] {
                    cr.line_to(x + bw * px, y + bh * py);
                }
                cr.line_to(x + bw - 4.0, y + bh - 3.0);
                let _ = cr.fill();
            }
            _ => {
                let mut at = y + 3.0;
                for part in [0.9, 0.75, 0.85, 0.6] {
                    if at + 2.0 > y + bh {
                        break;
                    }
                    if b.bullet {
                        cr.fill_rect(x, at, 2.0, 2.0, 0xFF5C_5850);
                        cr.fill_rect(x + 5.0, at, (bw - 5.0) * part, 2.0, line);
                    } else {
                        cr.fill_rect(x, at, bw * part, 2.0, line);
                    }
                    at += 7.0;
                }
            }
        }
    }
}

pub fn layout(v: &Rc<DeckView>) {
    let d = adw::Dialog::builder().title(&*t("Layout of this slide")).content_width(500).build();
    let (me, d2) = (v.me.clone(), d.clone());
    let flow = layout_cards(v, move |k| {
        d2.close();
        let Some(v) = me.upgrade() else { return };
        if !v.edit(|e| {
            e.select(None, false);
            match &k {
                Layout::Own(part) => {
                    e.set_layout_of(part);
                    true
                }
                Layout::Usual(k) => e.step(0, Touch::Slide, |e, i| e.change_layout(i as i32, *k as i32)),
            }
        }) {
            v.host.say("This slide cannot change its layout.");
        }
        v.canvas.grab_focus();
    });
    let l = gtk::Label::builder().label(&*t("The title and the text go to their new places.")).wrap(true).margin_start(14).margin_end(14).build();
    l.add_css_class("words");
    let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
    col.append(&l);
    col.append(&flow);
    let tv = adw::ToolbarView::builder().content(&gtk::ScrolledWindow::builder().child(&col).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).build()).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    d.set_child(Some(&tv));
    d.present(Some(&v.canvas));
}

/// All built-in themes as small pictures.
pub fn theme(v: &Rc<DeckView>) {
    let d = adw::Dialog::builder().title(&*t("Theme")).content_width(560).content_height(480).build();
    let flow = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).max_children_per_line(4).min_children_per_line(2).row_spacing(10).column_spacing(10).margin_start(14).margin_end(14).margin_top(6).margin_bottom(14).homogeneous(true).build();
    for t in themes::builtin() {
        let area = gtk::DrawingArea::builder().content_width(116).content_height(66).accessible_role(gtk::AccessibleRole::Presentation).build();
        let c = t.colors.clone();
        let font = t.major_font.clone();
        area.set_draw_func(move |_, cr, w, h| {
            use voffice_draw::ink::Ink;
            let (w, h) = (f64::from(w), f64::from(h));
            let o = |c: u32| 0xFF00_0000 | c;
            cr.fill_rect(0.0, 0.0, w, h, o(c.lt1));
            let l = voffice_draw::fonts::layout(&crate::i18n::t("Title"), &voffice_draw::fonts::desc(Some(&font), 14.0, true, false));
            cr.color(o(c.dk2));
            cr.text(8.0, 6.0, &l);
            for (i, a) in c.accent.iter().enumerate() {
                cr.fill_rect(8.0 + i as f64 * (w - 16.0) / 6.0, h - 18.0, (w - 16.0) / 6.0 - 3.0, 10.0, o(*a));
            }
        });
        let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
        col.append(&area);
        col.append(&gtk::Label::new(Some(&t.name)));
        let b = gtk::Button::builder().child(&col).build();
        b.add_css_class("sheet-card");
        ui::name(&b, &t.name);
        let (me, d) = (v.me.clone(), d.clone());
        b.connect_clicked(move |_| {
            d.close();
            if let Some(v) = me.upgrade() {
                v.edit_all(|e| e.step(0, Touch::All, |e, _| e.apply_theme(&t)));
            }
        });
        flow.insert(&b, -1);
    }
    let tv = adw::ToolbarView::builder().content(&gtk::ScrolledWindow::builder().child(&flow).hscrollbar_policy(gtk::PolicyType::Never).build()).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    d.set_child(Some(&tv));
    d.present(Some(&v.canvas));
}

pub fn background(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        let old = v.ed.borrow().this().bg.map_or(0xFFFF_FFFF, |c| c as u32);
        let win = v.host.window();
        let start = crate::brand::rgba(old);
        let Ok(c) = gtk::ColorDialog::builder().title(&*t("Background colour")).with_alpha(false).build().choose_rgba_future(win.as_ref(), Some(&start)).await else { return };
        let f = |x: f32| (x * 255.0).round() as u32;
        let argb = (0xFF00_0000 | f(c.red()) << 16 | f(c.green()) << 8 | f(c.blue())) as i32;
        let all = ui::choose(&v.canvas, "Where does the colour go?", "", &[("one", "This slide", adw::ResponseAppearance::Default), ("all", "All slides", adw::ResponseAppearance::Suggested)]).await;
        if all == "all" {
            v.edit_all(|e| {
                e.step(0, Touch::All, |e, i| {
                    e.set_background(i as i32, Some(argb));
                    e.apply_background_to_all(i as i32);
                })
            });
        } else {
            v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_background(i as i32, Some(argb))));
        }
    });
}

pub fn background_picture(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        let Some(b) = ui::pick_picture(v.host.window().map(|w| w.upcast())).await else { return };
        let Some(i) = v.image_input(b) else {
            v.host.say("Voffice cannot read this picture.");
            return;
        };
        if !v.edit(|e| e.step(0, Touch::Slide, |e, k| e.set_background_picture(k as i32, &i))) {
            v.host.say("This slide cannot have a picture behind it.");
        }
    });
}

pub fn size(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        let (w, h) = v.size();
        const NAMES: [&str; 6] = ["Wide screen, 16:9", "Old screen, 4:3", "Screen, 16:10", "Small wide screen, 16:9", "A4 paper", "Letter paper"];
        let now = sizes::match_size(w as f32, h as f32).and_then(|p| sizes::PRESETS.iter().position(|q| q.id == p.id)).unwrap_or(0);
        let l = [Field::Pick("Size", words(&NAMES), now), Field::Pick("The objects", words(&["All fit on the slide", "Fill the slide", "Stretch with the slide"]), 0)];
        let Some(a) = ui::form(&v.canvas, "Slide size", "It changes all slides.", &l, "Apply").await else { return };
        let p = sizes::PRESETS[pick(&a[0]).min(5)];
        let fit = [1, 2, 0][pick(&a[1]).min(2)];
        v.edit_all(|e| e.step(0, Touch::All, |e, _| e.set_slide_size(p.w_pt, p.h_pt, fit)));
    });
}

pub fn numbers(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        let a = ui::choose(&v.canvas, "Slide numbers", "Show a number on each slide?", &[("off", "No numbers", adw::ResponseAppearance::Default), ("on", "Show numbers", adw::ResponseAppearance::Suggested)]).await;
        if a != "cancel" {
            v.edit_all(|e| e.step(0, Touch::All, |e, _| e.set_slide_numbers(a == "on")));
        }
    });
}

const TRANSITIONS: [(&str, TransitionKind); 11] = [
    ("None", TransitionKind::None),
    ("Fade", TransitionKind::Fade),
    ("Push", TransitionKind::Push),
    ("Wipe", TransitionKind::Wipe),
    ("Cover", TransitionKind::Cover),
    ("Zoom", TransitionKind::Zoom),
    ("Morph", TransitionKind::Morph),
    ("Split", TransitionKind::Split),
    ("Reveal", TransitionKind::Reveal),
    ("Cut", TransitionKind::Cut),
    ("Dissolve", TransitionKind::Dissolve),
];

pub fn transition(v: &Rc<DeckView>) {
    let v = v.clone();
    go(async move {
        let old = v.ed.borrow().this().fx.unwrap_or_default();
        let dirs = [Dir::Left, Dir::Right, Dir::Up, Dir::Down];
        let l = [
            Field::Pick("The slide comes in with", TRANSITIONS.iter().map(|t| t.0.to_string()).collect(), TRANSITIONS.iter().position(|t| t.1 == old.kind).unwrap_or(0)),
            Field::Pick("It moves to the", words(&["Left", "Right", "Top", "Bottom"]), dirs.iter().position(|d| *d == old.direction).unwrap_or(0)),
            Field::Number("Seconds", f64::from(old.duration_or_default()) / 1000.0, 0.0, 20.0, 1),
            Field::Number("Next slide by itself after seconds (0: on a click)", old.advance_after_ms.map_or(0.0, |m| f64::from(m) / 1000.0), 0.0, 3600.0, 0),
            Field::Switch("For all slides", false),
        ];
        let Some(a) = ui::form(&v.canvas, "Transition", "", &l, "Apply").await else { return };
        let ms = |t: &str| (t.parse::<f64>().unwrap_or(0.0) * 1000.0) as u32;
        let t = Transition { kind: TRANSITIONS[pick(&a[0]).min(10)].1, direction: dirs[pick(&a[1]).min(3)], duration_ms: ms(&a[2]), advance_after_ms: Some(ms(&a[3])).filter(|m| *m > 0) };
        if a[4] == "1" {
            v.edit_all(|e| {
                let n = e.deck().slides.len();
                e.step(0, Touch::All, |e, _| (0..n).for_each(|i| e.set_transition_fx(i as i32, &t)));
            });
        } else {
            v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_transition_fx(i as i32, &t)));
        }
    });
}

const COME: [&str; 10] = ["Fade in", "Appear", "Fly in", "Zoom in", "Wipe in", "Float in", "Split", "Wheel", "Grow and turn", "Bounce"];
const LEAVE: [&str; 8] = ["Fade out", "Disappear", "Fly out", "Zoom out", "Wipe out", "Float out", "Split away", "Shrink and turn"];
const STRESS: [&str; 7] = ["Pulse", "Grow", "Spin", "Turn see-through", "Colour pulse", "Teeter", "Bold flash"];
const MOVE: [&str; 5] = ["Move right", "Move down", "Move in a curve", "Move in a circle", "Move across"];

fn effect_name(a: &Anim) -> &'static str {
    let l: &[&str] = match a.class { EffectClass::Entrance => &COME, EffectClass::Exit => &LEAVE, EffectClass::Emphasis => &STRESS, EffectClass::Motion => &MOVE };
    l.get(usize::from(a.effect)).copied().unwrap_or("Effect")
}

/// The animations of the slide, in their order, and a row to add one to the selected objects.
pub fn animate(v: &Rc<DeckView>) {
    let d = adw::Dialog::builder().title(&*t("Animations")).content_width(460).content_height(520).build();
    let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(12).margin_start(14).margin_end(14).margin_top(4).margin_bottom(14).build();
    let keys: Vec<u32> = {
        let mut e = v.ed.borrow_mut();
        let ids = e.selected.clone();
        let i = e.slide() as i32;
        ids.iter().filter_map(|id| e.file().editor().key_of(i, *id)).map(|k| k as u32).collect()
    };
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    ui::name(&list, "Animations of this slide");
    let refill: Rc<RefCell<Option<Rc<dyn Fn()>>>> = Default::default();
    let set = {
        let me = v.me.clone();
        Rc::new(move |l: Vec<Anim>| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.step(0, Touch::Slide, |e, i| e.set_anims(i as i32, &l)));
            }
        })
    };
    let fill: Rc<dyn Fn()> = {
        let (me, list, set, refill) = (v.me.clone(), list.clone(), set.clone(), Rc::downgrade(&refill));
        Rc::new(move || {
            let Some(v) = me.upgrade() else { return };
            list.remove_all();
            let (anims, names): (Vec<Anim>, Vec<String>) = {
                let mut e = v.ed.borrow_mut();
                let l = e.this().anims.clone();
                let i = e.slide() as i32;
                let objects: Vec<(i32, String)> = e.objects().iter().map(|o| (o.id, o.label.clone())).collect();
                let keys: Vec<(Option<i32>, String)> = objects.into_iter().map(|(id, n)| (e.file().editor().key_of(i, id), n)).collect();
                let names = l
                    .iter()
                    .map(|a| {
                        let k = Some(a.key as i32);
                        let text = e.this().shapes.iter().find(|s| s.key == k).map(documents_core::edit::deck::shape_words).unwrap_or_default();
                        let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(40).collect();
                        if text.is_empty() { keys.iter().find(|x| x.0 == k).map_or_else(|| t("Object").into_owned(), |x| x.1.clone()) } else { text }
                    })
                    .collect();
                (l, names)
            };
            if anims.is_empty() {
                let r = adw::ActionRow::builder().title(&*t("Nothing moves on this slide yet")).build();
                list.append(&r);
            }
            for (i, a) in anims.iter().enumerate() {
                let when = match a.trigger { Trigger::OnClick => "on a click", Trigger::WithPrevious => "with the one before", Trigger::AfterPrevious => "after the one before" };
                let r = adw::ActionRow::builder().title(glib::markup_escape_text(&names[i])).subtitle(format!("{}, {}", t(effect_name(a)), t(when))).build();
                let act = |icon: &str, tip: &str, f: Box<dyn Fn(&mut Vec<Anim>)>| {
                    let b = ui::icon_button(icon, tip, "");
                    b.set_valign(gtk::Align::Center);
                    let (anims, set, refill) = (anims.clone(), set.clone(), refill.clone());
                    b.connect_clicked(move |_| {
                        let mut l = anims.clone();
                        f(&mut l);
                        set(l);
                        if let Some(f) = refill.upgrade().and_then(|r| r.borrow().clone()) {
                            glib::idle_add_local_once(move || f());
                        }
                    });
                    b
                };
                if i > 0 {
                    r.add_suffix(&act("go-up-symbolic", "Earlier", Box::new(move |l| l.swap(i, i - 1))));
                }
                r.add_suffix(&act("user-trash-symbolic", "Remove", Box::new(move |l| _ = l.remove(i))));
                list.append(&r);
            }
        })
    };
    refill.replace(Some(fill.clone()));
    fill();
    col.append(&list);

    if keys.is_empty() {
        let l = gtk::Label::builder().label(&*t("Select an object on the slide to add an animation to it.")).wrap(true).build();
        l.add_css_class("words");
        col.append(&l);
    } else {
        let form = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        form.add_css_class("boxed-list");
        let all: Vec<(EffectClass, u16, &str)> = [(EffectClass::Entrance, &COME[..]), (EffectClass::Emphasis, &STRESS[..]), (EffectClass::Motion, &MOVE[..]), (EffectClass::Exit, &LEAVE[..])]
            .into_iter()
            .flat_map(|(c, l)| l.iter().enumerate().filter(move |(i, _)| (*i as u16) < effect_count(c)).map(move |(i, n)| (c, i as u16, *n)))
            .collect();
        let names: Vec<&str> = all.iter().map(|a| a.2).collect();
        let what = adw::ComboRow::builder().title(&*t("New animation")).model(&ui::texts(&names)).build();
        let when = adw::ComboRow::builder().title(&*t("It starts")).model(&ui::texts(&["On a click", "With the one before", "After the one before"])).build();
        let long = adw::SpinRow::with_range(0.0, 20.0, 0.1);
        long.set_title(&t("Seconds (0: the usual time)"));
        long.set_digits(1);
        form.append(&what);
        form.append(&when);
        form.append(&long);
        col.append(&form);
        let b = gtk::Button::builder().label(&*t("Add")).halign(gtk::Align::End).build();
        b.add_css_class("suggested-action");
        let (me, fill) = (v.me.clone(), fill.clone());
        b.connect_clicked(move |_| {
            let Some(v) = me.upgrade() else { return };
            let mut l = v.ed.borrow().this().anims.clone();
            let (class, effect, _) = all[(what.selected() as usize).min(all.len() - 1)];
            for (i, k) in keys.iter().enumerate() {
                // More than one object: the others come with the first one.
                let t = if i > 0 { Trigger::WithPrevious } else { [Trigger::OnClick, Trigger::WithPrevious, Trigger::AfterPrevious][when.selected().min(2) as usize] };
                l.push(Anim::new(*k, class, effect, t, 0, (long.value() * 1000.0) as u32));
            }
            set(l);
            fill();
        });
        col.append(&b);
    }
    let tv = adw::ToolbarView::builder().content(&gtk::ScrolledWindow::builder().child(&col).hscrollbar_policy(gtk::PolicyType::Never).build()).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    d.set_child(Some(&tv));
    d.connect_closed(move |_| _ = refill.take());
    d.present(Some(&v.canvas));
}
