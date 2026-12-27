//! Every command of the PDF view, as actions with the prefix "ed".

use crate::tf;
use super::{dialogs, render, tools, PdfView, Tool};
use crate::ui::{self, Acts};
use gtk::prelude::*;
use std::rc::Rc;

const KEYS: [(&str, &str); 13] = [
    ("<Control>c", "ed.copy"),
    ("<Control>Insert", "ed.copy"),
    ("<Control>a", "ed.select-all"),
    ("<Control>h", "ed.highlight-now"),
    ("<Control>u", "ed.underline"),
    ("<Control>r", "ed.turn::90"),
    ("<Control><Shift>r", "ed.turn::-90"),
    ("<Control><Alt>m", "ed.tool::note"),
    ("<Control><Alt>p", "ed.tool::pen"),
    ("<Control><Alt>t", "ed.tool::text"),
    ("<Control>g", "win.find-next"),
    ("<Control><Shift>g", "win.find-previous"),
    ("<Shift>F3", "win.find-previous"),
];

fn mark(v: &Rc<PdfView>, kind: &str, rgb: u32) {
    let who = crate::word::author();
    if v.edit(|e| e.mark(kind, rgb, &who)) {
        let mut e = v.ed.borrow_mut();
        e.anchor = e.head;
        drop(e);
        v.sync();
    }
}

fn pages(v: &Rc<PdfView>) -> Vec<usize> {
    v.panel.borrow().as_ref().map(|p| p.pages(v)).unwrap_or_default()
}

pub fn add(v: &Rc<PdfView>) {
    let a = Acts { group: v.actions.clone(), me: v.me.clone() };
    ui::keys(&v.canvas, &KEYS);
    a.on("copy", |v| v.copy());
    a.on("select-all", |v| {
        v.ed.borrow_mut().select_all();
        v.sync();
    });
    a.choice("tool", "select", |v, id| {
        if let Some(t) = tools::TOOLS.iter().find(|t| t.0 == id) {
            // A second click on a tool puts it away.
            v.set_tool(if v.tool.get() == t.1 { Tool::Select } else { t.1 });
        }
    });
    a.with("highlight", |v, c| mark(v, "Highlight", u32::from_str_radix(c, 16).unwrap_or(0xFFD54A)));
    a.on("highlight-now", |v| mark(v, "Highlight", 0xFFD54A));
    a.on("underline", |v| mark(v, "Underline", 0x2B5BA6));
    a.on("strike", |v| mark(v, "StrikeOut", 0xC4421A));
    a.with("width", |v, w| {
        v.width.set(w.parse().unwrap_or(2.0));
        v.canvas.grab_focus();
    });
    a.on("mark-edit", |v| {
        let m = v.mark.borrow().clone();
        if let Some(m) = m {
            dialogs::edit_mark(v, &m);
        }
    });
    a.on("mark-delete", |v| {
        let m = v.mark.take();
        if let Some(m) = m {
            v.edit(|e| e.delete_mark(&m));
        }
    });
    a.on("sign", dialogs::sign);
    a.on("redact", super::redact::start);
    a.on("redact-find", super::redact::find);
    a.on("redact-clear", |v| super::redact::clear(v));
    a.on("redact-now", super::redact::now);
    a.with("turn", |v, d| {
        let l = pages(v);
        v.edit(|e| e.rotate(&l, d.parse().unwrap_or(90)));
    });
    a.on("turn-right", |v| {
        let l = pages(v);
        v.edit(|e| e.rotate(&l, 90));
    });
    a.on("page-copy", |v| {
        let l = pages(v);
        v.edit(|e| e.duplicate_pages(&l));
    });
    a.on("page-delete", |v| {
        let l = pages(v);
        if v.edit(|e| e.delete_pages(&l)) {
            if let Some(p) = &*v.panel.borrow() {
                p.pick([]);
            }
            v.host.say(&match l.len() {
                1 => tf!("Page {a} is deleted. Ctrl+Z brings it back.", a = l[0] + 1),
                n => tf!("{n} pages are deleted. Ctrl+Z brings them back.", n = n),
            });
        }
    });
    a.on("page-blank", |v| {
        let at = pages(v).last().map_or(0, |p| p + 1);
        if v.edit(|e| e.apply(|b| documents_core::pdf::insert_blank_pages(b, at, 1))) {
            v.show_page(at, 0.0);
        }
    });
    a.on("page-file", |v| dialogs::insert_file(v, pages(v).last().map_or(0, |p| p + 1)));
    a.on("extract", |v| dialogs::extract(v, pages(v)));
    a.on("crop", |v| dialogs::crop(v, pages(v)));
    a.on("copy-page", |v| {
        let p = v.ed.borrow().page;
        let (bytes, size) = (v.ed.borrow().bytes().clone(), v.sizes.borrow()[p]);
        let k = (200.0f64 / 72.0).min(5000.0 / size.0.max(size.1));
        let t = render::picture(&bytes, p, size, k).and_then(crate::strip::texture);
        match t {
            Some(t) => {
                v.canvas.clipboard().set_texture(&t);
                v.host.say(&tf!("Page {a} is on the clipboard as a picture.", a = p + 1));
            }
            None => v.host.say("The picture of this page could not be made."),
        }
    });
    a.on("numbers", dialogs::numbers);
    a.on("header", dialogs::header);
    a.on("watermark", dialogs::watermark);
    a.on("split", dialogs::split);
    a.on("optimise", dialogs::optimise);
    a.on("flatten", dialogs::flatten);
    a.on("archive", dialogs::archive);
    a.on("metadata", dialogs::metadata);
    a.on("verify", dialogs::verify);
}
