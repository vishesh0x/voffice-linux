//! The questions that the document view asks.

use crate::tf;
use super::panel::author;
use super::WordView;
use crate::i18n::t;
use crate::ui;
use adw::prelude::*;
use documents_core::doc::{PageSetup, Run};
use gtk::{gio, glib};
use std::rc::Rc;
use documents_core::edit::word::Kind;
use voffice_draw::word::Pos;

fn go(f: impl std::future::Future<Output = ()> + 'static) {
    glib::spawn_future_local(f);
}

pub fn link(v: &Rc<WordView>) {
    let v = v.clone();
    go(async move {
        let (old, words) = {
            let e = v.ed.borrow();
            let old = v.link_at(e.range().0).unwrap_or_default();
            (old, e.copy().iter().map(|p| p.text()).collect::<Vec<_>>().join(" "))
        };
        let has = v.ed.borrow().has_selection();
        let mut fields = vec![("Address", old.as_str())];
        if !has {
            fields.push(("Words", words.as_str()));
        }
        let Some(a) = ui::ask(&v.canvas, "Link", "A web address, a mail address, or # and the name of a bookmark. Leave it empty to remove the link.", &fields, "Apply").await else { return };
        let url = clean_link(&a[0]);
        v.edit(|e| {
            let style = |r: &mut Run| {
                r.link = url.clone();
                r.u = url.is_some();
                r.color = if url.is_some() { 0xFF11_55CCu32 as i32 } else { 0 };
            };
            if !e.has_selection() {
                if !old.is_empty() {
                    // The whole old link changes.
                    let at = e.head.at;
                    let runs = e.para(&at).map(|p| p.runs).unwrap_or_default();
                    let mut o = 0;
                    let mut span: Option<(usize, usize)> = None;
                    for r in &runs {
                        let n = o + r.text.len();
                        if r.link.as_deref() == Some(old.as_str()) {
                            span = match span {
                                Some((a, b)) if b == o => Some((a, n)),
                                Some(s) if s.0 <= e.head.off && e.head.off <= s.1 => Some(s),
                                _ => Some((o, n)),
                            };
                        }
                        o = n;
                    }
                    if let Some((a, b)) = span {
                        e.select(voffice_draw::word::Pos::new(at, a), voffice_draw::word::Pos::new(at, b));
                    }
                } else if let Some(u) = &url {
                    let words = a.get(1).filter(|w| !w.is_empty()).unwrap_or(u).clone();
                    let (rev, by) = e.tracked();
                    let mut r = Run { text: words, rev, by, ..e.typing_format() };
                    style(&mut r);
                    e.insert_paras(vec![documents_core::doc::Para::new(documents_core::doc::PStyle::Body, vec![r])], Kind::Other);
                    return;
                }
            }
            e.format(Kind::Other, style);
        });
        v.canvas.grab_focus();
    });
}

/// An address that a person typed, made whole: "voffice.in" becomes "https://voffice.in".
pub fn clean_link(s: &str) -> Option<String> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    if s.starts_with('#') || s.contains("://") || s.starts_with("mailto:") || s.starts_with("tel:") {
        return Some(s.into());
    }
    if s.contains('@') && !s.contains('/') {
        return Some(format!("mailto:{s}"));
    }
    Some(format!("https://{s}"))
}

pub fn bookmark(v: &Rc<WordView>) {
    let v = v.clone();
    go(async move {
        if let Some(a) = ui::ask(&v.canvas, "Bookmark", "A name for this place. A link can go to it.", &[("Name", "")], "Add").await {
            v.edit(|e| e.add_bookmark(&a[0]));
            v.host.say("Bookmark added.");
        }
    });
}

pub fn new_note(v: &Rc<WordView>, end: bool) {
    let v = v.clone();
    go(async move {
        let title = if end { "New endnote" } else { "New footnote" };
        if let Some(t) = ui::ask_words(&v.canvas, title, "", "Add").await {
            v.edit(|e| e.add_note(end, t.trim()));
            v.canvas.grab_focus();
        }
    });
}

pub fn note(v: &Rc<WordView>, end: bool, k: usize) {
    let v = v.clone();
    go(async move {
        let old = {
            let e = v.ed.borrow();
            (if end { &e.doc.endnotes } else { &e.doc.footnotes }).get(k - 1).cloned()
        };
        let Some(old) = old else { return };
        let title = format!("{} {k}", t(if end { "Endnote" } else { "Footnote" }));
        if let Some(t) = ui::ask_words(&v.canvas, &title, &old, "Save").await {
            v.edit(|e| if t.trim().is_empty() { e.remove_note(end, k) } else { e.set_note(end, k, t.trim()) });
        }
    });
}

pub fn text_box(v: &Rc<WordView>, i: Option<usize>) {
    let v = v.clone();
    go(async move {
        let old = i.and_then(|i| v.ed.borrow().doc.paras[i].text_box.as_ref().map(|b| b.text.clone())).unwrap_or_default();
        if let Some(t) = ui::ask_words(&v.canvas, "Text box", &old, if i.is_some() { "Save" } else { "Add" }).await {
            v.edit(|e| match i {
                Some(i) => e.change_para(i, Kind::Other, |p| {
                    if let Some(b) = &mut p.text_box {
                        b.text = t.clone();
                    }
                }),
                None => e.insert_text_box(&t),
            });
        }
    });
}

fn now() -> String {
    voffice_files::utc_stamp(std::time::SystemTime::now())
}

pub fn comment(v: &Rc<WordView>) {
    let v = v.clone();
    go(async move {
        if let Some(t) = ui::ask_words(&v.canvas, "New comment", "", "Add").await.filter(|t| !t.trim().is_empty()) {
            v.edit(|e| e.add_comment(t.trim(), &author(), &now(), None));
            if let Some(p) = &*v.panel.borrow() {
                p.show_comments();
            }
            v.host.say("Comment added. The list is in the sidebar (F9).");
        }
    });
}

pub fn reply(v: &Rc<WordView>, k: usize) {
    let v = v.clone();
    go(async move {
        if let Some(t) = ui::ask_words(&v.canvas, "Reply", "", "Reply").await.filter(|t| !t.trim().is_empty()) {
            v.edit(|e| e.add_comment(t.trim(), &author(), &now(), Some(k)));
        }
    });
}

/// A dialog with settings, a title and an Apply button.
fn sheet(title: &str, width: i32, page: &adw::PreferencesPage) -> (adw::Dialog, gtk::Button) {
    let d = adw::Dialog::builder().title(&*t(title)).content_width(width).build();
    let bar = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let cancel = gtk::Button::with_label(&t("Cancel"));
    let ok = gtk::Button::with_label(&t("Apply"));
    ok.add_css_class("suggested-action");
    bar.pack_start(&cancel);
    bar.pack_end(&ok);
    let t = adw::ToolbarView::new();
    t.add_top_bar(&bar);
    t.set_content(Some(page));
    d.set_child(Some(&t));
    d.set_default_widget(Some(&ok));
    let d2 = d.clone();
    cancel.connect_clicked(move |_| {
        d2.close();
    });
    (d, ok)
}

fn spin(title: &str, v: f64, lo: f64, hi: f64, step: f64, digits: u32) -> adw::SpinRow {
    let r = adw::SpinRow::with_range(lo, hi, step);
    r.set_title(&t(title));
    r.set_digits(digits);
    r.set_value(v);
    r
}

pub fn headers(v: &Rc<WordView>) {
    let page = adw::PreferencesPage::new();
    let d0 = {
        let e = v.ed.borrow();
        [e.doc.header.clone(), e.doc.footer.clone(), e.doc.first_header.clone(), e.doc.first_footer.clone(), e.doc.even_header.clone(), e.doc.even_footer.clone(), e.doc.watermark.clone()]
    };
    let (first, even) = {
        let e = v.ed.borrow();
        (e.doc.first_page, e.doc.even_odd)
    };
    let row = |title: &str, text: &str| adw::EntryRow::builder().title(&*t(title)).text(text.replace('\t', " | ")).build();
    let g = adw::PreferencesGroup::builder().title(&*t("Every page")).description(&*t("Write {PAGE} for the page number and {PAGES} for the number of pages. A | divides left, centre and right.")).build();
    let rows: Vec<adw::EntryRow> = ["Header", "Footer", "First header", "First footer", "Even header", "Even footer", "Watermark"].iter().zip(&d0).map(|(t, x)| row(t, x)).collect();
    g.add(&rows[0]);
    g.add(&rows[1]);
    page.add(&g);
    let own = |title: &str, on: bool, a: &adw::EntryRow, b: &adw::EntryRow| {
        let g = adw::PreferencesGroup::new();
        let x = adw::ExpanderRow::builder().title(&*t(title)).show_enable_switch(true).enable_expansion(on).expanded(on).build();
        x.add_row(a);
        x.add_row(b);
        g.add(&x);
        page.add(&g);
        x
    };
    let xf = own("Another one on the first page", first, &rows[2], &rows[3]);
    let xe = own("Other ones on even pages", even, &rows[4], &rows[5]);
    let g = adw::PreferencesGroup::new();
    g.add(&rows[6]);
    page.add(&g);
    let (d, ok) = sheet("Header and footer", 480, &page);
    let (me, d2) = (v.clone(), d.clone());
    ok.connect_clicked(move |_| {
        let t: Vec<String> = rows.iter().enumerate().map(|(i, r)| if i == 6 { r.text().to_string() } else { r.text().split('|').map(str::trim).collect::<Vec<_>>().join("\t") }).collect();
        // A field that was not touched keeps its text exactly.
        let t: Vec<String> = t.into_iter().zip(&d0).map(|(n, o)| if n.split('\t').map(str::trim).eq(o.split('\t').map(str::trim)) { o.clone() } else { n }).collect();
        me.ed.borrow_mut().set_rest(Kind::Other, |d| {
            d.header = t[0].clone();
            d.footer = t[1].clone();
            d.first_page = xf.enables_expansion();
            d.first_header = t[2].clone();
            d.first_footer = t[3].clone();
            d.even_odd = xe.enables_expansion();
            d.even_header = t[4].clone();
            d.even_footer = t[5].clone();
            d.watermark = t[6].clone();
        });
        me.changed_all();
        d2.close();
    });
    d.present(Some(&v.canvas));
}

const PAPERS: [(&str, f32, f32); 7] =
    [("A4", 595.3, 841.9), ("Letter", 612.0, 792.0), ("Legal", 612.0, 1008.0), ("A3", 841.9, 1190.6), ("A5", 419.5, 595.3), ("B5", 498.9, 708.7), ("Executive", 522.0, 756.0)];

pub fn page_setup(v: &Rc<WordView>) {
    let (p0, more): (PageSetup, bool) = {
        let e = v.ed.borrow();
        (e.page_here(), e.doc.paras.iter().any(|p| p.section_break))
    };
    let wide = p0.w > p0.h;
    let (pw, ph) = if wide { (p0.h, p0.w) } else { (p0.w, p0.h) };
    let mut names: Vec<String> = PAPERS.iter().map(|p| p.0.to_string()).collect();
    let mut at = PAPERS.iter().position(|p| (p.1 - pw).abs() < 3.0 && (p.2 - ph).abs() < 3.0);
    if at.is_none() {
        names.push(tf!("This file: {a} × {b} {c}", a = format!("{:.1}", crate::settings::from_pt(pw)), b = format!("{:.1}", crate::settings::from_pt(ph)), c = crate::settings::units()));
        at = Some(PAPERS.len());
    }
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::new();
    let list = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let paper = adw::ComboRow::builder().title(&*t("Paper")).model(&list).selected(at.unwrap_or(0) as u32).build();
    let turn = adw::ComboRow::builder().title(&*t("Direction")).model(&ui::texts(&["Upright", "Wide"])).selected(u32::from(wide)).build();
    g.add(&paper);
    g.add(&turn);
    page.add(&g);
    let unit = crate::settings::units();
    let mm = crate::settings::from_pt;
    let step = if unit == "in" { 0.05 } else if unit == "cm" { 0.1 } else { 1.0 };
    let digits = if unit == "mm" { 1 } else { 2 };
    let g = adw::PreferencesGroup::builder().title(tf!("Margins in {unit}", unit = unit)).build();
    let m: Vec<adw::SpinRow> = [("Top", p0.top), ("Bottom", p0.bottom), ("Left", p0.left), ("Right", p0.right)].iter().map(|(t, x)| spin(t, mm(*x), 0.0, crate::settings::margin_max(), step, digits)).collect();
    m.iter().for_each(|r| g.add(r));
    page.add(&g);
    let g = adw::PreferencesGroup::new();
    let cols = spin("Columns", f64::from(p0.cols.max(1)), 1.0, 4.0, 1.0, 0);
    let gap = spin(&tf!("Space between columns in {unit}", unit = unit), mm(p0.col_gap), 0.0, crate::settings::margin_max() * 0.4, step, digits);
    let nums = adw::SwitchRow::builder().title(&*t("Line numbers")).active(p0.line_numbers).build();
    g.add(&cols);
    g.add(&gap);
    g.add(&nums);
    page.add(&g);
    let whole = adw::SwitchRow::builder().title(&*t("Use for the whole document")).subtitle(&*t("Otherwise only for the section with the caret")).active(!more).build();
    if more {
        let g = adw::PreferencesGroup::new();
        g.add(&whole);
        page.add(&g);
    }
    let (d, ok) = sheet("Page setup", 460, &page);
    let (me, d2) = (v.clone(), d.clone());
    ok.connect_clicked(move |_| {
        let pt = |r: &adw::SpinRow, old: f32| {
            let n = crate::settings::to_pt(r.value());
            if (n - old).abs() < 0.2 { old } else { n }
        };
        let (w, h) = PAPERS.get(paper.selected() as usize).map_or((pw, ph), |p| (p.1, p.2));
        let (w, h) = if turn.selected() == 1 { (h, w) } else { (w, h) };
        let n = PageSetup { w, h, top: pt(&m[0], p0.top), bottom: pt(&m[1], p0.bottom), left: pt(&m[2], p0.left), right: pt(&m[3], p0.right), cols: cols.value() as i32, col_gap: pt(&gap, p0.col_gap), line_numbers: nums.is_active(), ..p0.clone() };
        if n.w - n.left - n.right < 72.0 || n.h - n.top - n.bottom < 72.0 {
            me.host.say("The margins leave no room for text. Use smaller margins.");
            return;
        }
        me.ed.borrow_mut().set_page(n, whole.is_active());
        me.changed_all();
        d2.close();
    });
    d.present(Some(&v.canvas));
}

pub fn paragraph(v: &Rc<WordView>) {
    let (p, look) = {
        let e = v.ed.borrow();
        let p = e.para(&e.range().0.at).unwrap_or_default();
        let look = e.doc.looks.of(&p);
        (p, look)
    };
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder().title(&*t("Space in points")).build();
    let before = spin("Before", f64::from(p.before.unwrap_or(look.before)), 0.0, 200.0, 1.0, 1);
    let after = spin("After", f64::from(p.after.unwrap_or(look.after)), 0.0, 200.0, 1.0, 1);
    let line = spin("Line spacing", f64::from(p.line.unwrap_or(look.line)), 0.5, 5.0, 0.05, 2);
    [&before, &after, &line].iter().for_each(|r| g.add(*r));
    page.add(&g);
    let g = adw::PreferencesGroup::builder().title(&*t("Indent in points")).build();
    let left = spin("Left", f64::from(p.indent), 0.0, 400.0, 6.0, 1);
    let first = spin("First line (below zero: a hanging indent)", f64::from(p.first_line), -200.0, 200.0, 6.0, 1);
    g.add(&left);
    g.add(&first);
    page.add(&g);
    let g = adw::PreferencesGroup::builder().title(&*t("Pages")).build();
    let (kn, kl, _) = p.keeps(&look);
    let sw = |name: &str, on: bool| adw::SwitchRow::builder().title(&*t(name)).active(on).build();
    let brk = sw("Start on a new page", p.page_break);
    let next = sw("Keep with the next paragraph", kn);
    let lines = sw("Keep all lines on one page", kl);
    [&brk, &next, &lines].iter().for_each(|r| g.add(*r));
    page.add(&g);
    let (d, ok) = sheet("Paragraph", 460, &page);
    let (me, d2) = (v.clone(), d.clone());
    ok.connect_clicked(move |_| {
        let val = |r: &adw::SpinRow, own: Option<f32>, look: f32| {
            let n = r.value() as f32;
            if (n - own.unwrap_or(look)).abs() < 0.006 { None } else { Some(n) }
        };
        let (b, a, l) = (val(&before, p.before, look.before), val(&after, p.after, look.after), val(&line, p.line, look.line));
        let (i, f) = (left.value() as f32, first.value() as f32);
        let (n, k) = ((next.is_active() != kn).then(|| next.is_active()), (lines.is_active() != kl).then(|| lines.is_active()));
        let (ci, cf, cb) = ((i - p.indent).abs() > 0.01, (f - p.first_line).abs() > 0.01, brk.is_active() != p.page_break);
        let pb = brk.is_active();
        me.edit(|e| {
            e.format_paras(Kind::Other, |p| {
                // Only what changed here, so that several paragraphs keep their own other settings.
                p.before = b.or(p.before);
                p.after = a.or(p.after);
                if l.is_some() {
                    p.set_line(l);
                }
                p.keep_next = n.or(p.keep_next);
                p.keep_lines = k.or(p.keep_lines);
                if ci {
                    p.indent = i;
                }
                if cf {
                    p.first_line = f;
                }
                if cb {
                    p.page_break = pb;
                }
            })
        });
        d2.close();
    });
    d.present(Some(&v.canvas));
}

/// The spelling, the grammar and style, and other words for the word at the caret, in one dialog. After each step the
/// dialog looks again, so that no place in it is out of date.
pub fn check(v: &Rc<WordView>) {
    let d = adw::Dialog::builder().title(&*t("Check the document")).content_width(560).content_height(620).build();
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&adw::HeaderBar::new());
    d.set_child(Some(&tv));
    // The word that a person asks about stays the same while the dialog is open.
    let (word, range) = {
        let e = v.ed.borrow();
        let (a, b) = e.range();
        let text = e.text_at(&a.at);
        let (s, n) = if a.at == b.at && a.off < b.off { (a.off, b.off) } else { documents_core::edit::text::word_at(&text, a.off.min(text.len())) };
        (text.get(s..n).unwrap_or("").trim().to_string(), (Pos::new(a.at, s), Pos::new(a.at, n)))
    };
    fill_check(v, &d, &tv, &Rc::new((word, range)));
    d.present(Some(&v.canvas));
}

type Asked = Rc<(String, (Pos, Pos))>;

/// How many rows a part of the dialog shows. The next ones come when the first ones are done.
const ROWS: usize = 40;

fn fill_check(v: &Rc<WordView>, d: &adw::Dialog, tv: &adw::ToolbarView, asked: &Asked) {
    let again = {
        let (v, d, tv, asked) = (Rc::downgrade(v), d.downgrade(), tv.downgrade(), asked.clone());
        Rc::new(move || {
            let me = (v.clone(), d.clone(), tv.clone(), asked.clone());
            // Later: the button that asks for it is in the page that goes.
            glib::idle_add_local_once(move || {
                if let (Some(v), Some(d), Some(tv)) = (me.0.upgrade(), me.1.upgrade(), me.2.upgrade()) {
                    fill_check(&v, &d, &tv, &me.3);
                }
            });
        })
    };
    let page = adw::PreferencesPage::new();
    page.add(&spelling_part(v, d, &again));
    page.add(&grammar_part(v, d, &again));
    if let Some(g) = words_part(v, d, asked) {
        page.add(&g);
    }
    tv.set_content(Some(&page));
}

fn row(title: &str, sub: &str) -> adw::ActionRow {
    adw::ActionRow::builder().title(title).subtitle(sub).use_markup(false).build()
}

fn small_button(label: &str, tip: &str, f: impl Fn() + 'static) -> gtk::Button {
    let b = gtk::Button::builder().label(label).tooltip_text(tip).valign(gtk::Align::Center).build();
    b.connect_clicked(move |_| f());
    b
}

/// The words before and after a place, for a person who must know which one it is.
fn around(text: &str, r: &std::ops::Range<usize>) -> String {
    let before: String = text[..r.start].chars().rev().take(28).collect::<Vec<_>>().into_iter().rev().collect();
    let after: String = text[r.end..].chars().take(28).collect();
    let cut = |n: usize, s: &str| if s.chars().count() < n { "" } else { "…" };
    format!("{}{before}{}{after}{}", cut(28, &before), &text[r.clone()], cut(28, &after)).replace(['\n', '\t', '\u{b}'], " ")
}

fn go_to(v: &WordView, a: Pos, b: Pos) {
    v.ed.borrow_mut().select(a, b);
    v.moved();
}

fn spelling_part(v: &Rc<WordView>, d: &adw::Dialog, again: &Rc<impl Fn() + 'static>) -> adw::PreferencesGroup {
    use crate::spelling;
    let g = adw::PreferencesGroup::builder().title(&*t("Spelling")).build();
    if !spelling::ready() {
        let (title, sub) = if !spelling::on() {
            (t("The spell check is off."), t("You can turn it on in the settings."))
        } else if voffice_files::dictionaries::list().is_empty() {
            (t("No dictionary found on this computer."), t("Install one with your software manager: search for “hunspell” and your language."))
        } else {
            (t("No language is chosen."), t("Choose one in the settings."))
        };
        let r = row(&title, &sub);
        if !spelling::on() {
            let again = again.clone();
            r.add_suffix(&small_button(&t("Turn on"), "", move || {
                let again = again.clone();
                let once = std::cell::Cell::new(true);
                spelling::watch(move || {
                    if once.replace(false) {
                        again();
                    }
                    false
                });
                spelling::turn(true);
            }));
        }
        g.add(&r);
        return g;
    }
    // Each wrong word one time, in the order of the document, with its first place and how many there are.
    let mut list: Vec<(String, Pos, Pos, String, usize)> = Vec::new();
    let mut at = std::collections::HashMap::new();
    for (a, text) in v.ed.borrow().texts() {
        for r in spelling::faults(&text).iter() {
            let i = *at.entry(text[r.clone()].to_string()).or_insert_with(|| {
                list.push((text[r.clone()].to_string(), Pos::new(a, r.start), Pos::new(a, r.end), around(&text, r), 0));
                list.len() - 1
            });
            list[i].4 += 1;
        }
    }
    if list.is_empty() {
        g.add(&row(&t("No wrong word found."), ""));
        return g;
    }
    let more = list.len().saturating_sub(ROWS);
    for (word, a, b, near, n) in list.into_iter().take(ROWS) {
        let r = row(&if n > 1 { format!("{word}  ×{n}") } else { word.clone() }, &near);
        r.set_activatable(true);
        r.set_tooltip_text(Some(&t("Show it in the document")));
        let (me, d2) = (Rc::downgrade(v), d.downgrade());
        r.connect_activated(move |_| {
            if let (Some(v), Some(d)) = (me.upgrade(), d2.upgrade()) {
                go_to(&v, a, b);
                d.close();
            }
        });
        let near = spelling::suggest(&word, 5);
        let menu = gio::Menu::new();
        let acts = gio::SimpleActionGroup::new();
        let (me, w, again2) = (Rc::downgrade(v), word.clone(), again.clone());
        let change = move |with: &str| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.replace_all(&w, with, true, true));
                again2();
            }
        };
        ui::action_with(&acts, "change", change.clone());
        let (me, w, again2) = (Rc::downgrade(v), word.clone(), again.clone());
        ui::action(&acts, "learn", move || {
            if let (Some(v), Err(e)) = (me.upgrade(), spelling::learn(&w)) {
                v.host.say(&e);
            }
            again2();
        });
        let (w, again2) = (word.clone(), again.clone());
        ui::action(&acts, "skip", move || {
            spelling::skip(&w);
            again2();
        });
        r.insert_action_group("row", Some(&acts));
        if let Some(first) = near.first().cloned() {
            let tip = if n > 1 { t("Change it in all places") } else { t("Change it") };
            r.add_suffix(&small_button(&first.clone(), &tip, move || change(&first)));
        }
        let part = gio::Menu::new();
        for w in near.iter().skip(1) {
            let item = gio::MenuItem::new(Some(&w.replace('_', "__")), None);
            item.set_action_and_target_value(Some("row.change"), Some(&w.to_variant()));
            part.append_item(&item);
        }
        menu.append_section(None, &part);
        menu.append_section(None, &ui::menu(&[("Add to my words", "row.learn"), ("Ignore this word", "row.skip")]));
        let b = gtk::MenuButton::builder().icon_name("view-more-symbolic").menu_model(&menu).valign(gtk::Align::Center).css_classes(["flat"]).build();
        ui::name(&b, &format!("{}: {word}", t("More for this word")));
        r.add_suffix(&b);
        g.add(&r);
    }
    if more > 0 {
        g.add(&row(&format!("{} {more}", t("Other wrong words, shown when these are done:")), ""));
    }
    g
}

fn grammar_part(v: &Rc<WordView>, d: &adw::Dialog, again: &Rc<impl Fn() + 'static>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title(&*t("Grammar and style")).build();
    let mut any = false;
    let texts = v.ed.borrow().texts();
    let issues = texts.iter().flat_map(|(at, text)| documents_core::docs::grammar::check(text, crate::i18n::code()).into_iter().map(move |i| (at, text, i)));
    for (at, text, issue) in issues.take(ROWS) {
        any = true;
        let byte = |n: u32| documents_core::edit::text::bytes(text, n as usize);
        let (a, b) = (Pos::new(*at, byte(issue.start)), Pos::new(*at, byte(issue.end)));
        let r = row(&issue.message, &around(text, &(a.off..b.off.max(a.off))));
        r.set_activatable(true);
        r.set_tooltip_text(Some(&t("Show it in the document")));
        let (me, d2) = (Rc::downgrade(v), d.downgrade());
        r.connect_activated(move |_| {
            if let (Some(v), Some(d)) = (me.upgrade(), d2.upgrade()) {
                go_to(&v, a, b);
                d.close();
            }
        });
        if let Some(fix) = issue.suggestions.into_iter().next() {
            let (me, again) = (Rc::downgrade(v), again.clone());
            r.add_suffix(&small_button(&fix.clone(), &t("Change it"), move || {
                if let Some(v) = me.upgrade() {
                    v.edit(|e| {
                        e.select(a, b);
                        e.insert(&fix, Kind::Other);
                    });
                    again();
                }
            }));
        }
        g.add(&r);
    }
    if !any {
        g.add(&row(&t("Nothing found."), ""));
    }
    g
}

fn words_part(v: &Rc<WordView>, d: &adw::Dialog, asked: &Asked) -> Option<adw::PreferencesGroup> {
    let (word, (a, b)) = &**asked;
    // After another step the word can be at another place: then there is nothing to change.
    let still = a.at == b.at && v.ed.borrow().text_at(&a.at).get(a.off..b.off).is_some_and(|w| w.trim() == word);
    if word.is_empty() || !still {
        return None;
    }
    let g = adw::PreferencesGroup::builder().title(glib::markup_escape_text(&format!("{} “{word}”", t("Other words for")))).build();
    let same = documents_core::docs::thesaurus::synonyms(word);
    if same.is_empty() {
        g.add(&row(&t("The thesaurus does not know this word."), ""));
    }
    for syn in same {
        let r = row(&syn, "");
        let (me, d2, a, b) = (Rc::downgrade(v), d.downgrade(), *a, *b);
        r.add_suffix(&small_button(&t("Use"), "", move || {
            if let (Some(v), Some(d)) = (me.upgrade(), d2.upgrade()) {
                v.edit(|e| {
                    e.select(a, b);
                    e.insert(&syn, Kind::Other);
                });
                d.close();
            }
        }));
        g.add(&r);
    }
    Some(g)
}

/// Word count for the whole document, and for the selection when there is
/// one. The status line already shows the word total; this is the detail.
pub fn count(v: &Rc<WordView>) {
    use crate::i18n::{number, t};
    use std::borrow::Cow;

    let pages = v.layout().pages.len();
    let (all, picked) = {
        let e = v.ed.borrow();
        let all: Vec<String> = e.doc.paras.iter().filter(|p| !p.is_block()).map(|p| p.text()).collect();
        let picked = e.has_selection().then(|| e.copy().iter().map(|p| p.text()).collect::<Vec<_>>());
        (all, picked)
    };
    let page = adw::PreferencesPage::new();
    let group = |title: Cow<'_, str>, texts: &[String], with_pages: bool| {
        let n = documents_core::edit::text::counts(texts);
        let g = adw::PreferencesGroup::builder().title(&*title).build();
        let rows: [(Cow<'_, str>, f64); 6] = [
            (t("Words"), n.words as f64),
            (t("Characters"), n.characters as f64),
            (t("Characters without spaces"), n.without_spaces as f64),
            (t("Sentences"), n.sentences as f64),
            (t("Paragraphs"), n.paragraphs as f64),
            (t("Pages"), pages as f64),
        ];
        for (i, (label, value)) in rows.into_iter().enumerate() {
            if i == 5 && !with_pages {
                continue;
            }
            let row = adw::ActionRow::builder().title(&*label).build();
            row.add_suffix(&gtk::Label::new(Some(&number(value, 0))));
            g.add(&row);
        }
        page.add(&g);
    };
    if let Some(picked) = &picked {
        group(t("Selection"), picked, false);
    }
    group(t("Whole document"), &all, true);
    let d = adw::Dialog::builder().title(&*t("Word count")).content_width(420).build();
    let bar = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let close = gtk::Button::with_label(&t("Close"));
    let d2 = d.clone();
    close.connect_clicked(move |_| {
        d2.close();
    });
    bar.pack_end(&close);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    tv.set_content(Some(&page));
    d.set_child(Some(&tv));
    d.present(Some(&v.canvas));
}
