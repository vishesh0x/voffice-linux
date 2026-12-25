//! The questions that the sheet view asks.

use super::{filter, typing, Object, SheetView};
use crate::ui::{self, Field};
use adw::prelude::*;
use documents_core::core_more::GoTo;
use documents_core::edit::sheet::Range;
use documents_core::sheet_analysis::Agg;
use documents_core::sheet_grid::{col_px, px_col};
use documents_core::{col_name, CondRule, Validation};
use gtk::glib;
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

/// The values that a list rule allows, beside the cell.
pub fn choices(v: &Rc<SheetView>) {
    let (at, l) = {
        let e = v.ed.borrow();
        let Some(r) = e.rule_at(e.active.0, e.active.1) else { return };
        (e.active, e.choices(r))
    };
    if l.is_empty() {
        v.host.say("The list of this cell is empty.");
        return;
    }
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    ui::name(&list, "Values for this cell");
    list.add_css_class("navigation-sidebar");
    for t in l.iter().take(1000) {
        list.append(&gtk::Label::builder().label(t).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(36).build());
    }
    let s = gtk::ScrolledWindow::builder().child(&list).propagate_natural_height(true).propagate_natural_width(true).max_content_height(280).hscrollbar_policy(gtk::PolicyType::Never).build();
    let p = filter::pop(v, at.0, at.1, &s);
    let me = v.me.clone();
    let q = p.clone();
    list.connect_row_activated(move |_, r| {
        q.popdown();
        if let (Some(v), Some(t)) = (me.upgrade(), l.get(r.index() as usize)) {
            v.edit(|e| e.enter(t, Range::cell(at.0, at.1)));
        }
    });
    if let Some(r) = list.row_at_index(0) {
        r.grab_focus();
    }
}

/// All functions with a search. A press puts the function into the cell.
pub fn functions(v: &Rc<SheetView>) {
    let v = v.clone();
    let d = adw::Dialog::builder().title("Functions").content_width(520).content_height(560).build();
    let find = gtk::SearchEntry::builder().placeholder_text("Name or what it does").hexpand(true).margin_start(12).margin_end(12).margin_bottom(6).build();
    ui::name(&find, "Find a function");
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    ui::name(&list, "Functions");
    list.add_css_class("navigation-sidebar");
    let all = Rc::new(documents_core::formula_help::functions());
    for f in all.iter() {
        let r = adw::ActionRow::builder().title(glib::markup_escape_text(&f.syntax)).subtitle(glib::markup_escape_text(&f.summary)).activatable(true).build();
        r.add_css_class("function-row");
        list.append(&r);
    }
    let (q, a) = (find.clone(), all.clone());
    list.set_filter_func(move |r| {
        let t = q.text().to_lowercase();
        a.get(r.index() as usize).is_some_and(|f| t.is_empty() || f.name.to_lowercase().contains(&t) || f.summary.to_lowercase().contains(&t))
    });
    let l = list.clone();
    find.connect_search_changed(move |_| l.invalidate_filter());
    let d2 = d.clone();
    let w = v.clone();
    list.connect_row_activated(move |_, r| {
        d2.close();
        if let Some(f) = all.get(r.index() as usize) {
            let (w, name) = (w.clone(), f.name.clone());
            glib::idle_add_local_once(move || typing::add_function(&w, &name));
        }
    });
    let body = gtk::Box::new(gtk::Orientation::Vertical, 0);
    body.append(&find);
    body.append(&gtk::ScrolledWindow::builder().child(&list).vexpand(true).hscrollbar_policy(gtk::PolicyType::Never).build());
    let tv = adw::ToolbarView::builder().content(&body).build();
    tv.add_top_bar(&adw::HeaderBar::new());
    d.set_child(Some(&tv));
    d.set_focus(Some(&find));
    d.present(Some(&v.canvas));
}

pub fn go_to(v: &SheetView, t: &GoTo) {
    if let Some(n) = &t.sheet {
        let i = v.ed.borrow().wb.names().iter().position(|x| x.eq_ignore_ascii_case(n));
        match i {
            Some(i) => v.show_sheet(i),
            None => {
                v.host.say(&format!("There is no sheet “{n}”."));
                return;
            }
        }
    }
    let f = |x: i32| x.max(0) as u32;
    v.ed.borrow_mut().select((f(t.r1), f(t.c1)), (f(t.r2), f(t.c2)));
    v.reveal(f(t.r1), f(t.c1));
    v.sync();
    v.host.folio();
}

pub fn chart_title(v: &Rc<SheetView>) {
    let Some(Object::Chart(k)) = v.object.get() else { return };
    if k >= v.ed.borrow().sheet().charts.len() {
        return;
    }
    let v = v.clone();
    go(async move {
        let old = v.ed.borrow().sheet().charts.get(k).map(|c| c.title.clone()).unwrap_or_default();
        if let Some(a) = ui::ask(&v.canvas, "Chart title", "", &[("Title", &old)], "Save").await {
            v.edit(|e| e.title_chart(k, a[0].trim()));
        }
    });
}

pub fn own_format(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let old = {
            let e = v.ed.borrow();
            let s = e.sheet();
            s.num_fmt_text.get(&e.active).cloned().or_else(|| documents_core::numfmt::code_text(s.fmt_of(e.active.0, e.active.1).num).map(Into::into)).unwrap_or_else(|| "#,##0.00".into())
        };
        let body = "0 is a digit, # is a digit that can be absent. Examples: #,##0.0 \"kg\", dd/mm/yyyy, 0.0%.";
        if let Some(a) = ui::ask(&v.canvas, "Own number format", body, &[("Format", &old)], "Apply").await {
            let code = a[0].trim().to_string();
            if code.is_empty() {
                return;
            }
            let n = documents_core::numfmt::code_of_text(&code);
            // A built-in number is used only for exactly the same text.
            let same = documents_core::numfmt::code_text(n) == Some(code.as_str());
            v.edit(|e| if same { e.number_format(n, None) } else { e.number_format(16, Some(&code)) });
        }
    });
}

pub fn merge(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let n = v.ed.borrow().merge_loses();
        if n > 0 {
            let t = format!("Only the first text stays. {n} other cell{} will be empty.", if n == 1 { "" } else { "s" });
            if ui::choose(&v.canvas, "Merge these cells?", &t, &[("cancel", "Cancel", adw::ResponseAppearance::Default), ("ok", "Merge", adw::ResponseAppearance::Destructive)]).await != "ok" {
                return;
            }
        }
        v.edit(documents_core::edit::sheet::SheetEdit::merge);
    });
}

pub fn width(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (g, now) = {
            let g = v.ed.borrow().range();
            (g, v.grid().cols.size(g.c1))
        };
        let f = [Field::Number("Width in pixels", now.round(), 0.0, 1500.0, 0)];
        if let Some(a) = ui::form(&v.canvas, "Column width", "", &f, "Apply").await {
            let w = px_col(a[0].parse().unwrap_or(now));
            v.edit(|e| (g.c1..=g.c2.min(g.c1 + 500)).for_each(|c| e.set_width(c, Some(w), 41)));
            let _ = col_px;
        }
    });
}

pub fn height(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (g, now) = {
            let g = v.ed.borrow().range();
            (g, v.grid().rows.size(g.r1))
        };
        let f = [Field::Number("Height in pixels", now.round(), 0.0, 545.0, 0)];
        if let Some(a) = ui::form(&v.canvas, "Row height", "", &f, "Apply").await {
            let h = (a[0].parse().unwrap_or(now) * 0.75) as f32;
            v.edit(|e| if g.whole_rows() { e.set_height(g.r1, Some(h), 42) } else { (g.r1..=g.r2.min(g.r1 + 2000)).for_each(|r| e.set_height(r, Some(h), 42)) });
        }
    });
}

/// The titles of a block's columns, or their letters.
fn heads(v: &SheetView, g: Range, head: bool) -> Vec<String> {
    let e = v.ed.borrow();
    (g.c1..=g.c2.min(g.c1 + 200))
        .map(|c| {
            let t = e.wb.shown(e.wb.current, g.r1, c);
            if head && !t.trim().is_empty() { t } else { format!("Column {}", col_name(c)) }
        })
        .collect()
}

pub fn sort(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (g, head, at) = {
            let e = v.ed.borrow();
            let (g, head) = e.table();
            (g, head, e.active.1.clamp(g.c1, g.c2) - g.c1)
        };
        let f = [
            Field::Pick("Sort by", heads(&v, g, head), at as usize),
            Field::Pick("Order", words(&["A to Z, smallest first", "Z to A, largest first"]), 0),
            Field::Switch("The first row has titles", head),
        ];
        if let Some(a) = ui::form(&v.canvas, "Sort", &format!("The rows of {} move.", g.name()), &f, "Sort").await {
            super::commands::sort(&v, g, a[2] == "1", g.c1 + pick(&a[0]) as u32, a[1] == "0");
        }
    });
}

pub fn split(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let f = [Field::Pick("Split at", words(&["Comma", "Semicolon", "Space", "Tab", "Line |", "Hyphen"]), 0)];
        if let Some(a) = ui::form(&v.canvas, "Split text into columns", "The parts go into the cells on the right and take the place of what is there.", &f, "Split").await {
            let c = [',', ';', ' ', '\t', '|', '-'][pick(&a[0]).min(5)];
            v.edit(|e| e.split_column(c));
        }
    });
}

pub fn pivot(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (g, _) = v.ed.borrow().table();
        if g.r2 <= g.r1 {
            v.host.say("Select a block with a row of titles first.");
            return;
        }
        let l = heads(&v, g, true);
        let mut across = words(&["Nothing"]);
        across.extend(l.iter().cloned());
        let last = l.len() - 1;
        let f = [
            Field::Pick("One row for each", l.clone(), 0),
            Field::Pick("One column for each", across, 0),
            Field::Pick("Numbers from", l, last),
            Field::Pick("Show", words(&["Sum", "Count", "Average", "Smallest", "Largest"]), 0),
        ];
        if let Some(a) = ui::form(&v.canvas, "Summary table", "Voffice adds the table on a new sheet.", &f, "Make").await {
            let agg = [Agg::Sum, Agg::CountA, Agg::Average, Agg::Min, Agg::Max][pick(&a[3]).min(4)];
            v.force(|e| e.pivot(pick(&a[0]), pick(&a[1]).checked_sub(1), pick(&a[2]), agg));
        }
    });
}

const COMPARE: [&str; 8] = ["more than", "less than", "at least", "at most", "equal to", "not equal to", "between", "not between"];

pub fn rule(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let old = { let e = v.ed.borrow(); e.rule_at(e.active.0, e.active.1).cloned().unwrap_or_default() };
        let list = if old.items.is_empty() { old.v1.trim_start_matches('=').to_string() } else { old.items.join(", ") };
        let is_list = old.kind == 0;
        let f = [
            Field::Pick("The cell takes", words(&["A value from a list", "A whole number", "A number", "A text of a length"]), usize::from(old.kind.min(3))),
            Field::Text("List: words with commas, or cells such as F1:F9", if is_list { list } else { String::new() }),
            Field::Pick("Number or length", words(&COMPARE), usize::from(old.op.min(7))),
            Field::Text("Number", if is_list { String::new() } else { old.v1.clone() }),
            Field::Text("Second number, for “between”", old.v2.clone()),
            Field::Text("Message for a wrong value", old.error.clone()),
        ];
        let Some(a) = ui::form(&v.canvas, "Rule for entries", "", &f, "Apply").await else { return };
        let kind = pick(&a[0]) as u8;
        let mut r = Validation { kind, op: pick(&a[2]) as u8, allow_blank: true, error: a[5].trim().into(), ..Default::default() };
        if kind == 0 {
            let t = a[1].trim();
            if t.is_empty() {
                v.host.say("The list needs one value or more.");
                return;
            }
            if documents_core::core_more::choices_range(t).is_empty() || !t.contains(':') {
                r.items = t.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect();
            } else {
                r.v1 = format!("={t}");
            }
        } else {
            r.v1 = a[3].trim().into();
            r.v2 = a[4].trim().into();
            if r.v1.parse::<f64>().is_err() || (r.op >= 6 && r.v2.parse::<f64>().is_err()) {
                v.host.say("The rule needs a number.");
                return;
            }
        }
        v.edit(|e| e.set_validation(Some(r)));
    });
}

pub fn cond(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let mut kinds = words(&COMPARE);
        kinds.extend(words(&["with the text", "empty", "not empty"]));
        let f = [
            Field::Pick("Cells that are", kinds, 0),
            Field::Text("Value", String::new()),
            Field::Text("Second value, for “between”", String::new()),
            Field::Pick("Look", words(&["Red", "Yellow", "Green", "Blue", "Bold text only"]), 0),
        ];
        let g = v.ed.borrow().used();
        let Some(a) = ui::form(&v.canvas, "Highlight cells", &format!("For {}.", g.name()), &f, "Apply").await else { return };
        let (fill, color, bold) = [(0xFFF9_DCD0, 0xFF8A_2A0C, false), (0xFFFF_F2CC, 0xFF6B_4E00, false), (0xFFD9_EAD3, 0xFF1E_5B2E, false), (0xFFD3_E1F7, 0xFF1C_3F78, false), (0, 0, true)][pick(&a[3]).min(4)];
        let op = pick(&a[0]) as u8;
        if op < 9 && a[1].trim().is_empty() {
            v.host.say("Type a value for the rule.");
            return;
        }
        let r = CondRule::cell(g.r1, g.c1, g.r2, g.c2, op, a[1].trim().into(), a[2].trim().into(), fill, color, bold);
        v.edit(|e| e.add_rule(r));
    });
}

pub fn note(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (name, old) = {
            let e = v.ed.borrow();
            (documents_core::ref_name(e.active.0, e.active.1), e.sheet().comments.get(&e.active).cloned().unwrap_or_default())
        };
        if let Some(t) = ui::ask_words(&v.canvas, &format!("Note on {name}"), &old, "Save").await {
            v.edit(|e| e.set_note(&t));
        }
    });
}

pub fn picture(v: &Rc<SheetView>, replace: bool) {
    let v = v.clone();
    go(async move {
        let Some(b) = ui::pick_picture(v.host.window().map(|w| w.upcast())).await else { return };
        match v.object.get() {
            Some(Object::Picture(k)) if replace => match ui::office_picture(b) {
                Some(b) => {
                    let size = documents_core::office_logic::picture_size(&b);
                    let ext = if b.starts_with(&[0xFF, 0xD8]) { "jpeg" } else { "png" };
                    v.edit(|e| {
                        e.change_picture(k, 0, |p| {
                            if let Some((w, h)) = size.filter(|s| s.0 > 0) {
                                p.cy = (p.cx as f64 * f64::from(h) / f64::from(w)) as i64;
                            }
                            p.data = b;
                            p.ext = ext.into();
                        })
                    });
                }
                None => v.host.say("Voffice cannot read this picture."),
            },
            _ => {
                v.insert_picture(b);
                let k = v.ed.borrow().sheet().pictures.len();
                if k > 0 {
                    v.object.set(Some(Object::Picture(k - 1)));
                    v.sync();
                }
            }
        }
    });
}

pub fn save_picture(v: &Rc<SheetView>) {
    let Some(Object::Picture(k)) = v.object.get() else { return };
    let Some((data, ext)) = v.ed.borrow().sheet().pictures.get(k).map(|p| (p.data.clone(), p.ext.clone())) else { return };
    let v = v.clone();
    go(async move { ui::save_bytes(v.host.window().map(|w| w.upcast()), &format!("Picture.{ext}"), data, &v.host).await });
}

// ---------------------------------------------------------------- sheets

pub fn rename(v: &Rc<SheetView>) {
    if !typing::end(v) {
        return;
    }
    let v = v.clone();
    go(async move {
        let (i, old) = {
            let e = v.ed.borrow();
            (e.wb.current, e.sheet().name.clone())
        };
        let Some(a) = ui::ask(&v.canvas, "Rename the sheet", "", &[("Name", &old)], "Rename").await else { return };
        let name = a[0].trim().to_string();
        if name == old {
            return;
        }
        if !v.ed.borrow().wb.can_rename(i, &name) {
            ui::tell(&v.canvas, "This name does not work", "A sheet needs its own name of 1 to 31 letters, without : \\ / ? * [ ].").await;
            return;
        }
        v.force(|e| e.book(0, |e| e.wb.rename_sheet(i, &name)));
    });
}

pub fn delete_sheet(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let (i, name, full, left) = {
            let e = v.ed.borrow();
            let s = e.sheet();
            (e.wb.current, s.name.clone(), !s.entries().is_empty() || !s.pictures.is_empty(), e.wb.book.sheets.iter().filter(|s| !s.hidden).count())
        };
        if left < 2 {
            v.host.say("One sheet must stay in view.");
            return;
        }
        if full && ui::choose(&v.canvas, &format!("Delete “{name}”?"), "Its cells go with it. You can undo this until you close the file.", &[("cancel", "Cancel", adw::ResponseAppearance::Default), ("ok", "Delete", adw::ResponseAppearance::Destructive)]).await != "ok" {
            return;
        }
        v.force(|e| {
            e.book(0, |e| {
                e.wb.delete_sheet(i);
                e.select((0, 0), (0, 0));
            })
        });
    });
}

pub fn show_hidden(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        let l: Vec<(usize, String)> = v.ed.borrow().wb.book.sheets.iter().enumerate().filter(|s| s.1.hidden).map(|(i, s)| (i, s.name.clone())).collect();
        if l.is_empty() {
            v.host.say("No sheet is hidden.");
            return;
        }
        let f = [Field::Pick("Sheet", l.iter().map(|x| x.1.clone()).collect(), 0)];
        if let Some(a) = ui::form(&v.canvas, "Show a hidden sheet", "", &f, "Show").await {
            let i = l[pick(&a[0]).min(l.len() - 1)].0;
            v.force(|e| {
                e.book(0, |e| {
                    e.wb.book.sheets[i].hidden = false;
                    e.wb.current = i;
                    e.select((0, 0), (0, 0));
                })
            });
        }
    });
}

pub fn tab_color(v: &Rc<SheetView>) {
    let v = v.clone();
    go(async move {
        const L: [(&str, u32); 8] = [("None", 0), ("Vermilion", 0xFFC4_421A), ("Orange", 0xFFE0_8A1E), ("Yellow", 0xFFE8_C62E), ("Green", 0xFF2B_7148), ("Blue", 0xFF2B_5BA6), ("Purple", 0xFF7A_4FB5), ("Pink", 0xFFC2_5A8E)];
        let now = v.ed.borrow().sheet().tab_color;
        let f = [Field::Pick("Colour", L.iter().map(|c| c.0.to_string()).collect(), L.iter().position(|c| c.1 == now).unwrap_or(0))];
        if let Some(a) = ui::form(&v.canvas, "Tab colour", "", &f, "Apply").await {
            let c = L[pick(&a[0]).min(7)].1;
            v.force(|e| {
                e.book(0, |e| {
                    let i = e.wb.current;
                    e.wb.book.sheets[i].tab_color = c;
                })
            });
        }
    });
}
