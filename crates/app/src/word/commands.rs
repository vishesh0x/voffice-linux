//! Every command of the document view, as actions with the prefix "ed".

use super::{dialogs, WordView};
use crate::ui;
use documents_core::doc::{PStyle, Run};
use gtk::prelude::*;
use gtk::{gio, glib};
use std::rc::Rc;
use documents_core::edit::word::{Kind, WordEdit};

pub const STYLES: [(PStyle, &str, &str); 13] = [
    (PStyle::Body, "body", "Body text"),
    (PStyle::Title, "title", "Title"),
    (PStyle::Subtitle, "subtitle", "Subtitle"),
    (PStyle::H1, "h1", "Heading 1"),
    (PStyle::H2, "h2", "Heading 2"),
    (PStyle::H3, "h3", "Heading 3"),
    (PStyle::H4, "h4", "Heading 4"),
    (PStyle::H5, "h5", "Heading 5"),
    (PStyle::H6, "h6", "Heading 6"),
    (PStyle::Quote, "quote", "Quote"),
    (PStyle::Code, "code", "Code"),
    (PStyle::Bullet, "bullet", "Bulleted list"),
    (PStyle::Number, "number", "Numbered list"),
];

pub const KEYS: [(&str, &str); 44] = [
    ("<Control>c", "ed.copy"),
    ("<Control>Insert", "ed.copy"),
    ("<Control>x", "ed.cut"),
    ("<Shift>Delete", "ed.cut"),
    ("<Control>v", "ed.paste"),
    ("<Shift>Insert", "ed.paste"),
    ("<Control><Shift>v", "ed.paste-plain"),
    ("<Control>a", "ed.select-all"),
    ("<Control>b", "ed.bold"),
    ("<Control>i", "ed.italic"),
    ("<Control>u", "ed.underline"),
    ("<Control><Shift>x", "ed.strike"),
    ("<Control>period", "ed.superscript"),
    ("<Control><Shift>p", "ed.superscript"),
    ("<Control><Shift>b", "ed.subscript"),
    ("<Control><Shift>k", "ed.small-caps"),
    ("<Control>backslash", "ed.clear"),
    ("<Control>space", "ed.clear"),
    ("<Control><Alt>0", "ed.style::body"),
    ("<Control><Alt>1", "ed.style::h1"),
    ("<Control><Alt>2", "ed.style::h2"),
    ("<Control><Alt>3", "ed.style::h3"),
    ("<Control><Alt>4", "ed.style::h4"),
    ("<Control><Shift>8", "ed.bullets"),
    ("<Control><Shift>7", "ed.numbers"),
    ("<Control>l", "ed.align::0"),
    ("<Control>e", "ed.align::1"),
    ("<Control>r", "ed.align::2"),
    ("<Control>j", "ed.align::3"),
    ("<Control>k", "ed.link"),
    ("<Control><Alt>m", "ed.comment"),
    ("<Control><Alt>f", "ed.footnote"),
    ("<Control><Alt>d", "ed.endnote"),
    ("<Control><Shift>e", "ed.track"),
    ("<Shift>F3", "ed.case::next"),
    ("<Control>bracketright", "ed.bigger"),
    ("<Control>bracketleft", "ed.smaller"),
    ("F7", "ed.check"),
    ("<Control><Shift>w", "ed.count"),
    ("<Control>m", "ed.indent"),
    ("<Control><Shift>m", "ed.outdent"),
    ("<Control>g", "win.find-next"),
    ("<Control><Shift>g", "win.find-previous"),
    ("<Control>h", "win.replace"),
];

fn on(v: &Rc<WordView>, name: &str, f: impl Fn(&Rc<WordView>) + 'static) {
    let me = Rc::downgrade(v);
    ui::action(&v.actions, name, move || {
        if let Some(v) = me.upgrade() {
            f(&v);
        }
    });
}

fn switch(v: &Rc<WordView>, name: &str, f: impl Fn(&Rc<WordView>) + 'static) {
    let me = Rc::downgrade(v);
    ui::switch(&v.actions, name, false, move || {
        if let Some(v) = me.upgrade() {
            f(&v);
        }
    });
}

fn choice(v: &Rc<WordView>, name: &str, first: &str, f: impl Fn(&Rc<WordView>, &str) + 'static) {
    let me = Rc::downgrade(v);
    ui::choice(&v.actions, name, first, move |x| {
        if let Some(v) = me.upgrade() {
            f(&v, x);
        }
    });
}

pub const SIZES: [f32; 18] = [8.0, 9.0, 10.0, 10.5, 11.0, 12.0, 14.0, 16.0, 18.0, 20.0, 24.0, 28.0, 32.0, 36.0, 48.0, 60.0, 72.0, 96.0];

/// The size that the selection shows: its own, or that of its style.
pub fn size_now(e: &WordEdit) -> f32 {
    let own = if e.has_selection() { e.selected_runs().first().map_or(0.0, |r| r.size) } else { e.typing_format().size };
    if own > 0.0 {
        return own;
    }
    e.para(&e.range().0.at).map_or(11.0, |p| e.doc.looks.of(&p).size_pt)
}

pub fn set_size(v: &WordView, pt: f32) {
    let pt = (pt.clamp(1.0, 400.0) * 2.0).round() / 2.0;
    v.edit(|e| e.format(Kind::Live(1), |r| r.size = pt));
}

pub fn set_font(v: &WordView, name: &str) {
    let name = name.to_string();
    v.edit(|e| e.format(Kind::Other, |r| r.font = Some(name.clone())));
}

pub fn add(v: &Rc<WordView>) {
    ui::keys(&v.canvas, &KEYS);
    on(v, "copy", |v| v.copy(false));
    on(v, "cut", |v| v.copy(true));
    on(v, "paste", |v| v.paste(false));
    on(v, "paste-plain", |v| v.paste(true));
    on(v, "select-all", |v| {
        v.ed.borrow_mut().select_all();
        v.sync();
        v.host.folio();
    });
    type Get = fn(&Run) -> bool;
    type Set = fn(&mut Run, bool);
    let flags: [(&str, Get, Set); 8] = [
        ("bold", |r| r.b, |r, on| r.b = on),
        ("italic", |r| r.i, |r, on| r.i = on),
        ("underline", |r| r.u, |r, on| {
            r.u = on;
            r.u_style = 0;
        }),
        ("strike", |r| r.strike, |r, on| r.strike = on),
        ("superscript", |r| r.va == 1, |r, on| r.va = i32::from(on)),
        ("subscript", |r| r.va == 2, |r, on| r.va = if on { 2 } else { 0 }),
        ("small-caps", |r| r.small_caps, |r, on| r.small_caps = on),
        ("hidden", |r| r.hidden, |r, on| r.hidden = on),
    ];
    for (name, get, set) in flags {
        switch(v, name, move |v| v.edit(|e| e.toggle(get, set)));
    }
    on(v, "clear", |v| v.edit(WordEdit::clear_format));
    choice(v, "style", "body", |v, x| match x.strip_prefix("own:") {
        Some(id) => v.edit(|e| e.set_style(PStyle::Body, Some(id))),
        None => {
            if let Some(s) = STYLES.iter().find(|s| s.1 == x) {
                v.edit(|e| e.set_style(s.0, None));
            }
        }
    });
    switch(v, "bullets", |v| v.edit(|e| e.toggle_list(PStyle::Bullet)));
    switch(v, "numbers", |v| v.edit(|e| e.toggle_list(PStyle::Number)));
    on(v, "indent", |v| v.edit(|e| e.indent(true)));
    on(v, "outdent", |v| v.edit(|e| e.indent(false)));
    choice(v, "align", "0", |v, x| {
        let a = x.parse().unwrap_or(0);
        v.edit(|e| e.set_side(a));
    });
    switch(v, "right-to-left", |v| v.edit(|e| { let on = !e.is_right_to_left(); e.set_right_to_left(on) }));
    choice(v, "line", "0", |v, x| {
        let k: f32 = x.parse().unwrap_or(0.0);
        v.edit(|e| e.format_paras(Kind::Other, |p| p.set_line((k > 0.0).then_some(k))));
    });
    on(v, "bigger", |v| {
        let s = size_now(&v.ed.borrow());
        set_size(v, SIZES.iter().copied().find(|x| *x > s + 0.01).unwrap_or(s + 10.0));
    });
    on(v, "smaller", |v| {
        let s = size_now(&v.ed.borrow());
        set_size(v, SIZES.iter().rev().copied().find(|x| *x < s - 0.01).unwrap_or((s - 1.0).max(1.0)));
    });
    let me = Rc::downgrade(v);
    ui::action_with(&v.actions, "case", move |x| {
        let Some(v) = me.upgrade() else { return };
        let mode = x.parse().unwrap_or_else(|_| {
            // Shift+F3 goes round: lower, UPPER, Title.
            let e = v.ed.borrow();
            let t: String = if e.has_selection() {
                e.selected_runs().iter().map(|r| r.text.as_str()).collect()
            } else {
                let t = e.text_at(&e.head.at);
                let (a, b) = documents_core::edit::text::word_at(&t, e.head.off);
                t[a..b].into()
            };
            if t == t.to_lowercase() { 2 } else if t == t.to_uppercase() { 3 } else { 1 }
        });
        v.edit(|e| e.change_case(mode));
    });
    on(v, "drop-cap", |v| v.edit(|e| e.format_paras(Kind::Other, |p| p.drop_cap = !p.drop_cap)));

    on(v, "picture", |v| {
        let v = v.clone();
        glib::spawn_future_local(async move {
            if let Some(b) = ui::pick_picture(v.host.window().map(|w| w.upcast())).await {
                v.insert_picture(b);
            }
        });
    });
    on(v, "picture-replace", |v| {
        let v = v.clone();
        glib::spawn_future_local(async move {
            let Some(i) = v.selected_object() else { return };
            if let Some(b) = ui::pick_picture(v.host.window().map(|w| w.upcast())).await.and_then(ui::office_picture) {
                v.edit(|e| {
                    e.change_para(i, Kind::Other, |p| {
                        if let (Some(m), Some(new)) = (&mut p.image, documents_core::doc::Image::from_raw(b, 1.0)) {
                            *m = documents_core::doc::Image { frac: m.frac, wrap: m.wrap, ..new };
                        }
                    })
                });
            }
        });
    });
    on(v, "picture-turn", |v| {
        if let Some(i) = v.selected_object() {
            v.edit(|e| {
                e.change_para(i, Kind::Other, |p| {
                    if let Some(m) = &mut p.image {
                        m.rotation = (m.rotation + 90) % 360;
                    }
                })
            });
        }
    });
    on(v, "picture-save", |v| {
        let v = v.clone();
        glib::spawn_future_local(async move {
            let Some((bytes, ext)) = v.selected_object().and_then(|i| v.ed.borrow().doc.paras[i].image.as_ref().map(|m| (m.bytes.clone(), m.ext.clone()))) else { return };
            ui::save_bytes(v.host.window().map(|w| w.upcast()), &format!("Picture.{ext}"), bytes, &v.host).await;
        });
    });
    choice(v, "picture-width", "", |v, x| {
        let k = x.parse::<f32>().unwrap_or(100.0) / 100.0;
        if let Some(i) = v.selected_object() {
            v.edit(|e| {
                e.change_para(i, Kind::Other, |p| {
                    if let Some(m) = &mut p.image {
                        m.frac = k;
                    }
                })
            });
        }
    });
    on(v, "text-box", |v| dialogs::text_box(v, None));
    let me = Rc::downgrade(v);
    ui::action_with(&v.actions, "table", move |x| {
        let Some(v) = me.upgrade() else { return };
        if let Some((r, c)) = x.split_once('x').and_then(|(r, c)| Some((r.parse().ok()?, c.parse().ok()?))) {
            v.edit(|e| e.insert_table(r, c));
            v.canvas.grab_focus();
        }
    });
    on(v, "page-break", |v| v.edit(WordEdit::page_break));
    on(v, "section-break", |v| v.edit(WordEdit::end_section));
    on(v, "link", dialogs::link);
    on(v, "bookmark", dialogs::bookmark);
    on(v, "footnote", |v| dialogs::new_note(v, false));
    on(v, "endnote", |v| dialogs::new_note(v, true));
    on(v, "comment", dialogs::comment);
    on(v, "headers", dialogs::headers);
    on(v, "page-setup", dialogs::page_setup);
    on(v, "paragraph", dialogs::paragraph);
    on(v, "check", dialogs::check);
    on(v, "equation", super::equation::open);
    let me = Rc::downgrade(v);
    ui::action_with(&v.actions, "spell-fix", move |w| {
        if let Some(v) = me.upgrade() {
            v.fix_wrong(w);
        }
    });
    on(v, "spell-learn", |v| {
        if let Some(e) = v.wrong_word().and_then(|w| crate::spelling::learn(&w).err()) {
            v.host.say(&e);
        }
    });
    on(v, "spell-skip", |v| {
        if let Some(w) = v.wrong_word() {
            crate::spelling::skip(&w);
        }
    });
    on(v, "count", dialogs::count);
    on(v, "date", |v| {
        if let Some(t) = glib::DateTime::now_local().ok().and_then(|d| d.format("%-d %B %Y").ok()) {
            v.edit(|e| e.insert(&t, Kind::Other));
        }
    });

    on(v, "row-above", |v| v.edit(|e| e.insert_row(false)));
    on(v, "row-below", |v| v.edit(|e| e.insert_row(true)));
    on(v, "col-left", |v| v.edit(|e| e.insert_col(false)));
    on(v, "col-right", |v| v.edit(|e| e.insert_col(true)));
    on(v, "row-delete", |v| v.edit(WordEdit::delete_rows));
    on(v, "col-delete", |v| v.edit(WordEdit::delete_cols));
    on(v, "table-delete", |v| v.edit(WordEdit::delete_table));
    on(v, "cells-merge", |v| v.edit(WordEdit::merge_cells));
    on(v, "cell-split", |v| v.edit(WordEdit::split_cell));
    choice(v, "cell-place", "0", |v, x| v.edit(|e| e.set_cells(None, x.parse().ok())));
    let table = |v: &Rc<WordView>, f: fn(&mut documents_core::doc::Table)| {
        v.edit(|e| {
            if let Some((p, ..)) = e.cell() {
                e.change_para(p, Kind::Other, |p| {
                    if let Some(t) = &mut p.table {
                        f(t);
                    }
                });
            }
        });
    };
    on(v, "table-lines", move |v| {
        table(v, |t| {
            t.borders = !t.borders;
            t.lines.clear();
        })
    });
    on(v, "table-header", move |v| table(v, |t| t.repeat_header = !t.repeat_header));
    on(v, "table-fit", move |v| table(v, |t| t.widths = documents_core::core_more::table_auto_fit(&t.rows)));
    on(v, "table-even", move |v| table(v, |t| t.widths.clear()));
    for (name, up) in [("table-sort-up", true), ("table-sort-down", false)] {
        on(v, name, move |v| {
            v.edit(|e| {
                let Some((p, _, c)) = e.cell() else { return };
                e.change_para(p, Kind::Other, |p| {
                    let Some(t) = &mut p.table else { return };
                    // Merged cells and cell colours belong to a place, so only a plain table is sorted.
                    if !t.spans.is_empty() {
                        return;
                    }
                    let order = documents_core::core_more::table_sort_order(&t.rows, c as i32, up, true);
                    let rich = std::mem::take(&mut t.rich);
                    t.rows = order.iter().map(|&i| t.rows[i as usize].clone()).collect();
                    for (to, from) in order.iter().enumerate() {
                        t.rich.extend(rich.iter().filter(|((r, _), _)| *r == *from as u32).map(|((_, c), ps)| ((to as u32, *c), ps.clone())));
                    }
                    t.rich.sort_by_key(|x| x.0);
                });
            });
        });
    }

    switch(v, "track", |v| {
        let on = !v.ed.borrow().track;
        v.ed.borrow_mut().track = on;
        v.host.say(if on { "Changes are recorded." } else { "Changes are no longer recorded." });
        v.sync();
    });
    let me = Rc::downgrade(v);
    ui::switch(&v.actions, "show-changes", true, move || {
        if let Some(v) = me.upgrade() {
            v.show_changes.set(!v.show_changes.get());
            v.lay_out(100);
            v.sync();
        }
    });
    let me = Rc::downgrade(v);
    ui::switch(&v.actions, "show-hidden", false, move || {
        if let Some(v) = me.upgrade() {
            let on = !v.show_hidden.get();
            v.show_hidden.set(on);
            v.ed.borrow_mut().show_hidden = on;
            v.lay_out(100);
            v.sync();
            v.host.say(if on { "Hidden text shows, with a wavy line under it. It does not print." } else { "Hidden text does not show." });
        }
    });
    on(v, "change-next", |v| {
        if !v.ed.borrow_mut().next_change(true) {
            v.host.say("There are no changes to review.");
        }
        v.moved();
    });
    on(v, "change-previous", |v| {
        if !v.ed.borrow_mut().next_change(false) {
            v.host.say("There are no changes to review.");
        }
        v.moved();
    });
    let resolve = |v: &Rc<WordView>, accept: bool, all: bool| {
        v.edit(|e| {
            e.resolve(accept, all);
            if !all {
                e.next_change(true);
            }
        });
        v.moved();
    };
    on(v, "change-accept", move |v| resolve(v, true, false));
    on(v, "change-reject", move |v| resolve(v, false, false));
    on(v, "change-accept-all", move |v| resolve(v, true, true));
    on(v, "change-reject-all", move |v| resolve(v, false, true));
    let _: &gio::SimpleActionGroup = &v.actions;
}
