//! Every command of the sheet view, as actions with the prefix "ed".

use super::{dialogs, typing, Object, SheetView};
use crate::ui::{self, Acts};
use documents_core::edit::sheet::{Paste, Range, SheetEdit};
use documents_core::sheet_grid::{COLS, ROWS};
use documents_core::{CellFmt, CondRule};
use gtk::glib;
use std::rc::Rc;
use voffice_draw::sheet;

/// Keys that work while the grid has the keyboard.
const KEYS: [(&str, &str); 38] = [
    ("<Control>c", "ed.copy"),
    ("<Control>Insert", "ed.copy"),
    ("<Control>x", "ed.cut"),
    ("<Shift>Delete", "ed.cut"),
    ("<Control>v", "ed.paste"),
    ("<Shift>Insert", "ed.paste"),
    ("<Control><Shift>v", "ed.paste-values"),
    ("<Control>a", "ed.select-all"),
    ("<Control>b", "ed.bold"),
    ("<Control>i", "ed.italic"),
    ("<Control>u", "ed.underline"),
    ("<Control>backslash", "ed.clear-formats"),
    ("<Control>d", "ed.fill-down"),
    ("<Control>r", "ed.fill-right"),
    ("<Control>space", "ed.select-col"),
    ("<Shift>space", "ed.select-row"),
    ("<Control>semicolon", "ed.date"),
    ("<Control><Shift>semicolon", "ed.time"),
    ("<Control>colon", "ed.time"),
    ("<Alt>equal", "ed.sum::SUM"),
    ("<Control><Shift>l", "ed.filter"),
    ("<Control>plus", "win.zoom::in"),
    ("<Control><Shift>1", "ed.number::4"),
    ("<Control>exclam", "ed.number::4"),
    ("<Control><Shift>5", "ed.number::2"),
    ("<Control>percent", "ed.number::2"),
    ("<Control><Shift>3", "ed.number::5"),
    ("<Control>numbersign", "ed.number::5"),
    ("<Control>9", "ed.rows-hide"),
    ("<Control>8", "ed.cols-hide"),
    ("<Control><Shift>9", "ed.rows-show"),
    ("<Control><Shift>8", "ed.cols-show"),
    ("<Control>KP_Add", "ed.row-insert"),
    ("<Control><Alt>equal", "ed.row-insert"),
    ("<Control><Alt>minus", "ed.row-delete"),
    ("<Shift>F2", "ed.note"),
    ("<Shift>F3", "ed.functions"),
    ("<Shift>F11", "ed.sheet-add"),
];

pub fn sort(v: &SheetView, g: Range, head: bool, c: u32, up: bool) {
    if v.edit(|e| e.sort(g, head, c, up)) == Some(false) {
        v.host.say("Voffice cannot sort this block, because it has merged cells.");
    }
}

fn quick_sort(v: &SheetView, up: bool) {
    let (g, head, c) = {
        let e = v.ed.borrow();
        let (g, head) = e.table();
        (g, head, e.active.1)
    };
    sort(v, g, head, c.clamp(g.c1, g.c2), up);
}

fn flip(v: &SheetView, live: u32, get: fn(&CellFmt) -> bool, set: fn(&mut CellFmt, bool)) {
    let on = {
        let e = v.ed.borrow();
        !get(&e.sheet().fmt_of(e.active.0, e.active.1))
    };
    v.edit(|e| e.format(live, |f| set(f, on)));
}

fn rule(v: &SheetView, f: impl FnOnce(&mut CondRule)) {
    let g = v.ed.borrow().used();
    let mut r = CondRule { r1: g.r1, c1: g.c1, r2: g.r2, c2: g.c2, ..Default::default() };
    f(&mut r);
    v.edit(|e| e.add_rule(r));
}

/// The time of the user's clock, as the number of a sheet.
fn now() -> f64 {
    let t = glib::DateTime::now_local().map(|d| (d.format("%Y-%m-%d").map(|s| s.to_string()).unwrap_or_default(), f64::from(d.hour() * 3600 + d.minute() * 60) / 86400.0));
    t.map_or(0.0, |(d, part)| documents_core::numfmt::date_serial(&d).unwrap_or(0.0) + part)
}

pub fn add(v: &Rc<SheetView>) {
    ui::keys(&v.canvas, &KEYS);
    let a = Acts { group: v.actions.clone(), me: v.me.clone() };
    a.on("copy", |v| v.copy(false));
    a.on("cut", |v| v.copy(true));
    a.on("paste", |v| v.paste(Paste::All));
    a.on("paste-values", |v| v.paste(Paste::Values));
    a.on("paste-formats", |v| v.paste(Paste::Formats));
    a.on("paste-turned", |v| v.paste(Paste::Transposed));
    a.on("typing-keep", |v| _ = typing::end(v));
    a.on("typing-cancel", |v| typing::cancel(v));
    a.on("functions", dialogs::functions);
    a.on("select-all", |v| {
        // First the block around the cell, then the whole sheet.
        let (g, now) = {
            let e = v.ed.borrow();
            (e.region(e.active.0, e.active.1), e.range())
        };
        if g.one() || g == now || now.whole_cols() {
            v.quiet_select((0, 0), (ROWS - 1, COLS - 1));
        } else {
            v.quiet_select((g.r1, g.c1), (g.r2, g.c2));
        }
    });
    a.on("select-col", |v| {
        let g = v.ed.borrow().range();
        v.quiet_select((0, g.c1), (ROWS - 1, g.c2));
    });
    a.on("select-row", |v| {
        let g = v.ed.borrow().range();
        v.quiet_select((g.r1, 0), (g.r2, COLS - 1));
    });

    a.switch("bold", |v| flip(v, 0, |f| f.bold, |f, on| f.bold = on));
    a.switch("italic", |v| flip(v, 0, |f| f.italic, |f, on| f.italic = on));
    a.switch("underline", |v| flip(v, 0, |f| f.underline, |f, on| f.underline = on));
    a.switch("wrap", |v| flip(v, 0, |f| f.wrap, |f, on| f.wrap = on));
    a.switch("shrink", |v| flip(v, 0, |f| f.shrink, |f, on| f.shrink = on));
    a.choice("align", "0", |v, t| _ = v.edit(|e| e.format(0, |f| f.align = t.parse().unwrap_or(0))));
    a.choice("valign", "0", |v, t| _ = v.edit(|e| e.format(0, |f| f.valign = t.parse().unwrap_or(0))));
    a.choice("turn", "0", |v, t| _ = v.edit(|e| e.format(0, |f| f.rotation = t.parse().unwrap_or(0))));
    a.with("border", |v, t| _ = v.edit(|e| e.borders(t.parse().unwrap_or(1), 0xFF00_0000)));
    a.choice("number", "0", |v, t| _ = v.edit(|e| e.number_format(t.parse().unwrap_or(0), None)));
    a.on("number-own", dialogs::own_format);
    a.on("digits-more", |v| _ = v.edit(|e| e.decimals(true)));
    a.on("digits-less", |v| _ = v.edit(|e| e.decimals(false)));
    a.on("clear", |v| _ = v.edit(SheetEdit::clear));
    a.on("clear-formats", |v| _ = v.edit(SheetEdit::clear_formats));
    a.switch("merge", |v| {
        let merged = {
            let e = v.ed.borrow();
            !e.area(e.active.0, e.active.1).one()
        };
        if merged {
            v.edit(SheetEdit::unmerge);
        } else {
            dialogs::merge(v);
        }
    });

    a.on("row-insert", |v| _ = v.edit(SheetEdit::insert_rows));
    a.on("col-insert", |v| _ = v.edit(SheetEdit::insert_cols));
    a.on("row-delete", |v| _ = v.edit(SheetEdit::delete_rows));
    a.on("col-delete", |v| _ = v.edit(SheetEdit::delete_cols));
    a.on("rows-hide", |v| _ = v.edit(|e| e.hide(true, true)));
    a.on("rows-show", |v| _ = v.edit(|e| e.hide(true, false)));
    a.on("cols-hide", |v| _ = v.edit(|e| e.hide(false, true)));
    a.on("cols-show", |v| _ = v.edit(|e| e.hide(false, false)));
    a.on("width", dialogs::width);
    a.on("height", dialogs::height);
    a.on("fit-width", |v| {
        let g = v.ed.borrow().used();
        v.edit(|e| (g.c1..=g.c2.min(g.c1 + 500)).for_each(|c| e.fit_width(c, &mut sheet::measure)));
    });
    a.on("fit-height", |v| {
        let r = v.ed.borrow().range().r1;
        v.edit(|e| e.set_height(r, None, 0));
    });
    a.with("freeze", |v, t| {
        let (r, c) = v.ed.borrow().active;
        let (r, c) = match t {
            "cell" => (r, c),
            "row" => (1, 0),
            "col" => (0, 1),
            _ => (0, 0),
        };
        v.canvas.scroll_to(0.0, 0.0);
        v.force(|e| e.freeze(r, c));
    });

    a.with("sum", |v, t| typing::sum(v, t));
    a.on("sort-up", |v| quick_sort(v, true));
    a.on("sort-down", |v| quick_sort(v, false));
    a.on("sort", dialogs::sort);
    a.switch("filter", |v| _ = v.edit(SheetEdit::toggle_filter));
    a.on("fill-down", |v| _ = v.edit(|e| e.fill(true)));
    a.on("fill-right", |v| _ = v.edit(|e| e.fill(false)));
    a.on("split", dialogs::split);
    a.on("duplicates", |v| {
        if let Some(n) = v.edit(SheetEdit::remove_duplicates) {
            v.host.say(&match n {
                0 => "No two rows are the same.".into(),
                1 => "1 duplicate row is gone.".into(),
                n => format!("{n} duplicate rows are gone."),
            });
        }
    });
    a.on("pivot", dialogs::pivot);
    a.on("rule", dialogs::rule);
    a.on("rule-clear", |v| _ = v.edit(|e| e.set_validation(None)));
    a.on("cond", dialogs::cond);
    a.with("cond-top", |v, t| {
        let op: u8 = t.parse().unwrap_or(0);
        rule(v, |r| {
            r.kind = 4;
            r.op = op;
            r.v1 = "10".into();
            (r.fill, r.color) = if op.is_multiple_of(2) { (0xFFD9_EAD3, 0xFF1E_5B2E) } else { (0xFFF9_DCD0, 0xFF8A_2A0C) };
        });
    });
    a.with("cond-look", |v, t| {
        rule(v, |r| match t {
            "bars" => (r.kind, r.fill) = (1, 0xFFF0_A98C),
            "colors" => (r.kind, r.fill, r.color2, r.color3) = (2, 0xFFF9_B9A3, 0xFFFF_F2CC, 0xFFA9_D5A5),
            "circles" => (r.kind, r.op) = (3, 1),
            _ => (r.kind, r.op) = (3, 0),
        });
    });
    a.on("cond-clear", |v| _ = v.edit(SheetEdit::clear_rules));

    a.with("chart", |v, t| {
        let kind = t.parse().unwrap_or(0);
        if let Some(Object::Chart(k)) = v.object.get() {
            if k >= v.ed.borrow().sheet().charts.len() {
                v.host.say("This chart stays as it is in the file. You can move it, change its size or delete it.");
                return;
            }
            v.edit(|e| e.change_chart(k, |c| c.kind = kind));
            return;
        }
        let (g, _) = v.ed.borrow().table();
        if g.one() {
            v.host.say("Select the cells for the chart first.");
            return;
        }
        let place = {
            let e = v.ed.borrow();
            let g = v.grid();
            documents_core::sheet_grid::box_place(&g, documents_core::sheet_grid::new_chart_box(&g, e.sheet()))
        };
        v.edit(|e| e.add_chart(kind, "", Some(place)));
        let Some(k) = v.ed.borrow().sheet().charts.len().checked_sub(1) else { return };
        v.object.set(Some(Object::Chart(k)));
        let b = documents_core::sheet_grid::chart_box(&v.grid(), v.ed.borrow().sheet(), k);
        let z = v.part().zoom;
        v.canvas.reveal(b.0 * z, b.1 * z, b.2 * z + 60.0, b.3 * z + 40.0, 10.0);
        v.sync();
    });
    a.on("chart-title", dialogs::chart_title);
    a.on("chart-cells", |v| {
        if let Some(Object::Chart(k)) = v.object.get() {
            let (g, head) = v.ed.borrow().table();
            v.edit(|e| {
                e.change_chart(k, |c| {
                    (c.r1, c.c1, c.r2, c.c2, c.header) = (g.r1, g.c1, g.r2, g.c2, head);
                })
            });
        }
    });
    a.on("object-delete", |v| {
        match v.object.take() {
            Some(Object::Picture(k)) => _ = v.edit(|e| e.delete_picture(k)),
            Some(Object::Chart(k)) => _ = v.edit(|e| e.delete_chart(k)),
            None => {}
        }
    });
    a.on("picture", |v| dialogs::picture(v, false));
    a.on("picture-replace", |v| dialogs::picture(v, true));
    a.on("picture-save", dialogs::save_picture);
    a.on("note", dialogs::note);
    a.on("date", |v| {
        let g = { let e = v.ed.borrow(); Range::cell(e.active.0, e.active.1) };
        let d = documents_core::numfmt::date_text(now().floor()).unwrap_or_default();
        v.edit(|e| e.enter(&d, g));
    });
    a.on("time", |v| {
        let g = { let e = v.ed.borrow(); Range::cell(e.active.0, e.active.1) };
        let t = documents_core::numfmt::time_text(now().fract());
        v.edit(|e| e.enter(&t, g));
    });

    a.on("sheet-add", |v| {
        if typing::end(v) {
            v.force(|e| {
                e.book(0, |e| {
                    e.wb.add_sheet();
                    e.select((0, 0), (0, 0));
                })
            });
        }
    });
    a.on("sheet-copy", |v| {
        v.force(|e| {
            e.book(0, |e| {
                let i = e.wb.current;
                e.wb.duplicate_sheet(i);
            })
        });
    });
    a.on("sheet-delete", dialogs::delete_sheet);
    a.on("sheet-rename", dialogs::rename);
    let shift = |v: &Rc<SheetView>, d: i32| {
        let (i, to) = {
            let e = v.ed.borrow();
            let l: Vec<usize> = e.wb.book.sheets.iter().enumerate().filter(|s| !s.1.hidden).map(|s| s.0).collect();
            let k = l.iter().position(|i| *i == e.wb.current).unwrap_or(0) as i32 + d;
            (e.wb.current, usize::try_from(k).ok().and_then(|k| l.get(k).copied()))
        };
        if let Some(to) = to {
            v.force(|e| e.book(0, |e| e.wb.move_sheet(i, to)));
        }
    };
    a.on("sheet-left", move |v| shift(v, -1));
    a.on("sheet-right", move |v| shift(v, 1));
    a.on("sheet-color", dialogs::tab_color);
    a.on("sheet-hide", |v| {
        let (i, left) = {
            let e = v.ed.borrow();
            (e.wb.current, e.wb.book.sheets.iter().filter(|s| !s.hidden).count())
        };
        if left < 2 {
            v.host.say("One sheet must stay in view.");
            return;
        }
        v.force(|e| {
            e.book(0, |e| {
                e.wb.book.sheets[i].hidden = true;
                e.wb.current = e.wb.book.sheets.iter().position(|s| !s.hidden).unwrap_or(0);
                e.select((0, 0), (0, 0));
            })
        });
    });
    a.on("sheet-show", dialogs::show_hidden);
    a.switch("grid-lines", |v| {
        v.force(|e| {
            e.book(0, |e| {
                let i = e.wb.current;
                let s = &mut e.wb.book.sheets[i];
                s.hide_gridlines = !s.hide_gridlines;
            })
        });
    });
    a.switch("protect", |v| {
        let on = !v.ed.borrow().sheet().protected;
        v.force(|e| {
            e.book(0, |e| {
                let i = e.wb.current;
                e.wb.book.sheets[i].protected = on;
            })
        });
        v.host.say(if on { "The cells of this sheet cannot change now." } else { "The cells of this sheet can change again." });
    });
}
