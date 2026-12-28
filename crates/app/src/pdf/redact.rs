//! Blacking out: areas that go for good. The person marks areas or words first; then each page with an area becomes a picture,
//! and the core takes out of the file all that the page had, and all other places where its words can be.

use crate::tf;
use super::{render, PdfView, Tool};
use crate::i18n::t;
use crate::ui;
use adw::prelude::*;
use documents_core::pdf::{Gray, RedactedPage};
use documents_core::pdf_text::Rect;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use voffice_draw::ink::Ink;

/// The marked areas (page, place from 0 to 1), and the bar that tells about them.
#[derive(Default)]
pub struct Areas {
    pub list: RefCell<Vec<(usize, Rect)>>,
    bar: RefCell<Option<Bar>>,
}

struct Bar {
    root: gtk::Box,
    text: gtk::Label,
    go: gtk::Button,
    clear: gtk::Button,
}

pub fn add_bar(v: &Rc<PdfView>) -> gtk::Widget {
    let root = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).halign(gtk::Align::Center).valign(gtk::Align::End).margin_bottom(18).margin_start(12).margin_end(12).visible(false).build();
    root.add_css_class("floating-bar");
    let text = gtk::Label::builder().wrap(true).xalign(0.0).build();
    let button = |label: &str, action: &str| gtk::Button::builder().label(&*t(label)).action_name(action).focus_on_click(false).build();
    let find = button("Find words…", "ed.redact-find");
    let clear = gtk::Button::builder().icon_name("edit-clear-all-symbolic").tooltip_text(&*t("Take away all marks")).action_name("ed.redact-clear").focus_on_click(false).css_classes(["flat"]).build();
    ui::name(&clear, "Take away all marks");
    let go = button("Remove for good…", "ed.redact-now");
    go.add_css_class("destructive-action");
    let close = gtk::Button::builder().icon_name("window-close-symbolic").tooltip_text(&*t("Stop")).focus_on_click(false).css_classes(["flat"]).build();
    ui::name(&close, "Stop");
    ui::on_click(&close, &v.me, |v| {
        v.areas.list.borrow_mut().clear();
        v.set_tool(Tool::Select);
    });
    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    for b in [&find, &clear, &go, &close] {
        buttons.append(b);
    }
    root.append(&text);
    root.append(&buttons);
    v.areas.bar.replace(Some(Bar { root: root.clone(), text, go, clear }));
    root.upcast()
}

/// The words on the bar follow the areas.
pub fn sync(v: &PdfView) {
    let bar = v.areas.bar.borrow();
    let Some(b) = &*bar else { return };
    let l = v.areas.list.borrow();
    b.root.set_visible(v.tool.get() == Tool::Redact || !l.is_empty());
    let mut pages: Vec<usize> = l.iter().map(|a| a.0).collect();
    pages.sort_unstable();
    pages.dedup();
    b.text.set_label(&match (l.len(), pages.len()) {
        (0, _) => t("Draw a box over what must go, or find words.").into_owned(),
        (n, p) => t("Marked: {n}. Pages: {p}.").replace("{n}", &n.to_string()).replace("{p}", &p.to_string()),
    });
    b.go.set_sensitive(!l.is_empty());
    b.clear.set_sensitive(!l.is_empty());
}

pub fn draw(v: &PdfView, cr: &gtk::cairo::Context, vis: &[usize], red: u32) {
    for (p, q) in v.areas.list.borrow().iter().filter(|a| vis.contains(&a.0)) {
        let b = v.page_box(*p);
        let r = (b.0 + f64::from(q.l) * b.2, b.1 + f64::from(q.t) * b.3, f64::from(q.r - q.l) * b.2, f64::from(q.b - q.t) * b.3);
        // One can still read what is under the mark, to check it.
        cr.fill_rect(r.0, r.1, r.2, r.3, 0x9000_0000);
        cr.frame_rect(r.0 - 0.5, r.1 - 0.5, r.2 + 1.0, r.3 + 1.0, 1.5, red);
    }
}

/// A drag makes an area; a click on an area takes it away.
pub fn drawn(v: &PdfView, page: usize, a: (f32, f32), b: (f32, f32), far: bool) {
    let mut l = v.areas.list.borrow_mut();
    if far {
        l.push((page, Rect { l: a.0.min(b.0), t: a.1.min(b.1), r: a.0.max(b.0), b: a.1.max(b.1) }));
    } else if let Some(i) = l.iter().rposition(|(p, q)| *p == page && q.l <= a.0 && a.0 <= q.r && q.t <= a.1 && a.1 <= q.b) {
        l.remove(i);
    }
    drop(l);
    v.sync();
}

/// The boxes of text, a little larger than the letters, so that no part of a letter stays.
fn add_text(v: &PdfView, page: usize, l: Vec<Rect>) -> usize {
    let size = v.sizes.borrow()[page];
    let ratio = (size.1 / size.0.max(1.0)) as f32;
    let mut all = v.areas.list.borrow_mut();
    let before = all.len();
    for r in l.into_iter().filter(|r| r.r > r.l && r.b > r.t) {
        let m = (r.b - r.t) * 0.15;
        let q = Rect { l: (r.l - m * ratio).max(0.0), t: (r.t - m).max(0.0), r: (r.r + m * ratio).min(1.0), b: (r.b + m).min(1.0) };
        if !all.iter().any(|(p, o)| *p == page && o.l <= q.l && o.t <= q.t && o.r >= q.r && o.b >= q.b) {
            all.push((page, q));
        }
    }
    all.len() - before
}

/// Marks the selected text, or takes the tool when nothing is selected.
pub fn start(v: &Rc<PdfView>) {
    let boxes: Vec<(usize, Vec<Rect>)> = {
        let mut e = v.ed.borrow_mut();
        if e.has_selection() { (0..e.pages()).map(|p| (p, e.selected_boxes(p))).filter(|b| !b.1.is_empty()).collect() } else { Vec::new() }
    };
    for (p, l) in boxes {
        add_text(v, p, l);
    }
    v.set_tool(Tool::Redact);
}

pub fn find(v: &Rc<PdfView>) {
    let v = v.clone();
    glib::spawn_future_local(async move {
        let title = t("Find words that must go");
        let body = t("Voffice marks each place in the whole file. Look at the marks before you remove them: text in a picture or a scan is not found.");
        let Some(a) = ui::ask(&v.canvas, &title, &body, &[(&t("Words"), "")], &t("Mark")).await else { return };
        let what = a[0].trim().to_string();
        if what.is_empty() {
            return;
        }
        let hits: Vec<(usize, Vec<Rect>)> = {
            let mut e = v.ed.borrow_mut();
            let l = e.find(&what, false, false);
            l.into_iter().map(|(a, b)| (a.0, e.boxes(a, b))).collect()
        };
        let first = hits.first().map(|h| (h.0, h.1.first().map_or(0.0, |r| f64::from(r.t))));
        let n = hits.len();
        for (p, l) in hits {
            add_text(&v, p, l);
        }
        if v.tool.get() != Tool::Redact {
            v.set_tool(Tool::Redact);
        }
        v.sync();
        match first {
            Some((p, y)) => {
                v.show_page(p, (y - 0.1).max(0.0));
                v.host.say(&t("Places found: {n}").replace("{n}", &n.to_string()));
            }
            None => v.host.say(&t("Nothing found.")),
        }
    });
}

pub fn clear(v: &PdfView) {
    v.areas.list.borrow_mut().clear();
    v.sync();
}

/// A page as a JPEG of 200 dots per inch, with the areas black, and the same picture in grey: the core looks there which words
/// can stay as text.
fn burned(bytes: &std::sync::Arc<Vec<u8>>, page: usize, size: (f64, f64), areas: &[Rect]) -> Result<RedactedPage, String> {
    let fail = || tf!("The picture of page {a} could not be made.", a = page + 1);
    let k = (200.0f64 / 72.0).min(5000.0 / size.0.max(size.1));
    let mut s = render::picture(bytes, page, size, k).ok_or_else(fail)?;
    let (w, h) = (s.width() as usize, s.height() as usize);
    let stride = s.stride() as usize;
    let mut rgb = vec![255u8; w * h * 3];
    {
        let d = s.data().map_err(|_| fail())?;
        for y in 0..h {
            for (o, p) in rgb[y * w * 3..].as_chunks_mut::<3>().0.iter_mut().zip(d[y * stride..].as_chunks::<4>().0).take(w) {
                // The page is on white paper.
                let paper = 255 - p[3];
                *o = [p[2].saturating_add(paper), p[1].saturating_add(paper), p[0].saturating_add(paper)];
            }
        }
    }
    for r in areas {
        let at = |v: f32, n: usize, up: bool| if up { (f64::from(v) * n as f64).ceil() as usize } else { (f64::from(v.max(0.0)) * n as f64).floor() as usize }.min(n);
        let (x0, x1, y0, y1) = (at(r.l, w, false), at(r.r, w, true), at(r.t, h, false), at(r.b, h, true));
        for y in y0..y1 {
            rgb[(y * w + x0) * 3..(y * w + x1) * 3].fill(0);
        }
    }
    let rgba: Vec<u8> = rgb.as_chunks::<3>().0.iter().flat_map(|p| [p[0], p[1], p[2], 255]).collect();
    let picture = Gray::of_rgba(&rgba, w, h, 600);
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 88).encode(&rgb, w as u32, h as u32, image::ExtendedColorType::Rgb8).map_err(|_| fail())?;
    Ok(RedactedPage { index: page, jpeg: out, boxes: areas.to_vec(), picture })
}

pub fn now(v: &Rc<PdfView>) {
    let mut by_page: BTreeMap<usize, Vec<Rect>> = BTreeMap::new();
    for (p, r) in v.areas.list.borrow().iter() {
        by_page.entry(*p).or_default().push(*r);
    }
    if by_page.is_empty() {
        return;
    }
    let v = v.clone();
    glib::spawn_future_local(async move {
        let pages = by_page.len();
        let body = [
            t("Pages that become pictures: {p}. The words that no black box touches can still be selected and searched.").replace("{p}", &pages.to_string()),
            t("Voffice also takes these things out of the whole file, because the same words can be there: bookmarks, attached files, scripts, the title and the author, and the text for screen readers. Forms on the other pages become fixed text.").into_owned(),
            t("Save the file under a new name if you want to keep the first one.").into_owned(),
        ]
        .join("\n\n");
        let go = t("Remove for good");
        let cancel = t("Cancel");
        if ui::choose(&v.canvas, &t("Remove what is marked?"), &body, &[("cancel", &cancel, adw::ResponseAppearance::Default), ("go", &go, adw::ResponseAppearance::Destructive)]).await != "go" {
            return;
        }
        v.commit_now();
        let (bytes, rev, sizes) = {
            let e = v.ed.borrow();
            (e.bytes().clone(), e.revision(), v.sizes.borrow().clone())
        };
        v.host.say(&t("Working…"));
        let r = gio::spawn_blocking(move || {
            let l = by_page.iter().map(|(p, a)| burned(&bytes, *p, sizes[*p], a)).collect::<Result<Vec<_>, String>>()?;
            documents_core::pdf::redact_pages(&bytes, &l)
        })
        .await
        .unwrap_or_else(|_| Err(t("This did not work with this file.").into_owned()));
        match r {
            _ if v.ed.borrow().revision() != rev => v.host.say(&t("The file changed in the meantime. Do it again.")),
            Ok(b) => {
                v.ed.borrow_mut().set(b);
                v.areas.list.borrow_mut().clear();
                v.set_tool(Tool::Select);
                v.changed(true);
                v.host.say(&t("The marked parts are gone. Save the file to keep it so."));
            }
            Err(e) => v.host.say(&e),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use documents_core::pdf_text::page;

    /// The words that no box touches can still be found; the covered one is gone.
    #[test]
    fn a_redacted_page_keeps_its_other_words() {
        let pdf = std::sync::Arc::new(include_bytes!("../../../../core/rust/core/tests/fixtures/fonts.pdf").to_vec());
        let before = page(&pdf, 0).unwrap();
        let secret = before.find("Café")[0];
        let new = burned(&pdf, 0, (612.0, 792.0), &[secret]).unwrap();
        let out = documents_core::pdf::redact_pages(&pdf, &[new]).unwrap();
        let after = page(&out, 0).unwrap();
        assert!(after.find("Café").is_empty());
        let words = |t: &str| t.split_whitespace().filter(|w| w.len() > 3 && !w.contains("Caf")).map(str::to_string).collect::<Vec<_>>();
        let (b, a) = (words(&before.text()), words(&after.text()));
        assert!(!b.is_empty() && b.iter().filter(|w| a.contains(w)).count() * 10 >= b.len() * 8, "{b:?}\n{a:?}");
    }
}
