//! The questions that the document view asks.

use super::panel::author;
use super::WordView;
use crate::ui;
use adw::prelude::*;
use documents_core::doc::{PageSetup, Run};
use gtk::glib;
use std::rc::Rc;
use documents_core::edit::word::Kind;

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
        let title = format!("{} {k}", if end { "Endnote" } else { "Footnote" });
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
    let d = adw::Dialog::builder().title(title).content_width(width).build();
    let bar = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let cancel = gtk::Button::with_label("Cancel");
    let ok = gtk::Button::with_label("Apply");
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
    r.set_title(title);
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
    let row = |title: &str, t: &str| adw::EntryRow::builder().title(title).text(t.replace('\t', " | ")).build();
    let g = adw::PreferencesGroup::builder().title("Every page").description("Write {PAGE} for the page number and {PAGES} for the number of pages. A | divides left, centre and right.").build();
    let rows: Vec<adw::EntryRow> = ["Header", "Footer", "First header", "First footer", "Even header", "Even footer", "Watermark"].iter().zip(&d0).map(|(t, x)| row(t, x)).collect();
    g.add(&rows[0]);
    g.add(&rows[1]);
    page.add(&g);
    let own = |title: &str, on: bool, a: &adw::EntryRow, b: &adw::EntryRow| {
        let g = adw::PreferencesGroup::new();
        let x = adw::ExpanderRow::builder().title(title).show_enable_switch(true).enable_expansion(on).expanded(on).build();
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
        names.push(format!("This file: {:.1} × {:.1} {}", crate::settings::from_pt(pw), crate::settings::from_pt(ph), crate::settings::units()));
        at = Some(PAPERS.len());
    }
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::new();
    let list = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let paper = adw::ComboRow::builder().title("Paper").model(&list).selected(at.unwrap_or(0) as u32).build();
    let turn = adw::ComboRow::builder().title("Direction").model(&gtk::StringList::new(&["Upright", "Wide"])).selected(u32::from(wide)).build();
    g.add(&paper);
    g.add(&turn);
    page.add(&g);
    let unit = crate::settings::units();
    let mm = crate::settings::from_pt;
    let step = if unit == "in" { 0.05 } else if unit == "cm" { 0.1 } else { 1.0 };
    let digits = if unit == "mm" { 1 } else { 2 };
    let g = adw::PreferencesGroup::builder().title(format!("Margins in {unit}")).build();
    let m: Vec<adw::SpinRow> = [("Top", p0.top), ("Bottom", p0.bottom), ("Left", p0.left), ("Right", p0.right)].iter().map(|(t, x)| spin(t, mm(*x), 0.0, crate::settings::margin_max(), step, digits)).collect();
    m.iter().for_each(|r| g.add(r));
    page.add(&g);
    let g = adw::PreferencesGroup::new();
    let cols = spin("Columns", f64::from(p0.cols.max(1)), 1.0, 4.0, 1.0, 0);
    let gap = spin(&format!("Space between columns in {unit}"), mm(p0.col_gap), 0.0, crate::settings::margin_max() * 0.4, step, digits);
    let nums = adw::SwitchRow::builder().title("Line numbers").active(p0.line_numbers).build();
    g.add(&cols);
    g.add(&gap);
    g.add(&nums);
    page.add(&g);
    let whole = adw::SwitchRow::builder().title("Use for the whole document").subtitle("Otherwise only for the section with the caret").active(!more).build();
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
    let g = adw::PreferencesGroup::builder().title("Space in points").build();
    let before = spin("Before", f64::from(p.before.unwrap_or(look.before)), 0.0, 200.0, 1.0, 1);
    let after = spin("After", f64::from(p.after.unwrap_or(look.after)), 0.0, 200.0, 1.0, 1);
    let line = spin("Line spacing", f64::from(p.line.unwrap_or(look.line)), 0.5, 5.0, 0.05, 2);
    [&before, &after, &line].iter().for_each(|r| g.add(*r));
    page.add(&g);
    let g = adw::PreferencesGroup::builder().title("Indent in points").build();
    let left = spin("Left", f64::from(p.indent), 0.0, 400.0, 6.0, 1);
    let first = spin("First line (below zero: a hanging indent)", f64::from(p.first_line), -200.0, 200.0, 6.0, 1);
    g.add(&left);
    g.add(&first);
    page.add(&g);
    let g = adw::PreferencesGroup::builder().title("Pages").build();
    let (kn, kl, _) = p.keeps(&look);
    let sw = |t: &str, on: bool| adw::SwitchRow::builder().title(t).active(on).build();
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

/// Spelling and grammar, as far as the core can do it offline: the core has
/// a grammar and style checker and a small thesaurus, but no spell
/// dictionary (Android uses the system one), so wrong spellings are not
/// marked here. That gap is named in the dialog instead of hidden.
pub fn check(v: &Rc<WordView>) {
    use crate::i18n::t;
    use documents_core::docs::{grammar, thesaurus};
    use voffice_draw::word::{Addr, Pos};

    // (paragraph, byte start, byte end, message, first suggestion)
    let mut issues: Vec<(usize, usize, usize, String, Option<String>)> = Vec::new();
    let (word, word_range) = {
        let e = v.ed.borrow();
        for (i, p) in e.doc.paras.iter().enumerate() {
            if p.is_block() {
                continue;
            }
            let text = p.text();
            for issue in grammar::check(&text, crate::i18n::code()) {
                let byte = |u16_at: u32| {
                    let mut units = 0u32;
                    for (b, ch) in text.char_indices() {
                        if units >= u16_at {
                            return b;
                        }
                        units += ch.len_utf16() as u32;
                    }
                    text.len()
                };
                issues.push((i, byte(issue.start), byte(issue.end), issue.message, issue.suggestions.into_iter().next()));
            }
        }
        // The word at the caret, or the selected word, for the thesaurus.
        let (a, b) = e.range();
        if a.at == b.at && a.off < b.off {
            let text = e.text_at(&a.at);
            let w = text.get(a.off..b.off).unwrap_or("").trim().to_string();
            (w, Some((a, b)))
        } else {
            let text = e.text_at(&a.at);
            let (s, en) = documents_core::edit::text::word_at(&text, a.off.min(text.len()));
            (text.get(s..en).unwrap_or("").to_string(), Some((Pos::new(a.at, s), Pos::new(a.at, en))))
        }
    };
    let synonyms = thesaurus::synonyms(&word);

    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder()
        .title(&*t("Grammar and style"))
        .description(&*t("Spelling is not checked yet: Voffice has no dictionary of its own on Linux."))
        .build();
    if issues.is_empty() {
        g.add(&adw::ActionRow::builder().title(&*t("Nothing found.")).build());
    }
    let d = adw::Dialog::builder().title(&*t("Check")).content_width(520).content_height(560).build();
    for (para, start, end, message, suggestion) in issues.into_iter().take(50) {
        let row = adw::ActionRow::builder().title(&message).subtitle(format!("{} {}", t("Paragraph"), para + 1)).build();
        if let Some(fix) = suggestion {
            let b = gtk::Button::builder().label(&fix).valign(gtk::Align::Center).build();
            let (me, d2) = (v.clone(), d.clone());
            b.connect_clicked(move |_| {
                me.edit(|e| {
                    e.select(Pos::new(Addr::body(para), start), Pos::new(Addr::body(para), end));
                    e.insert(&fix, Kind::Other);
                });
                me.host.say(&t("Fixed. Run the check again for the rest."));
                d2.close();
            });
            row.add_suffix(&b);
        }
        g.add(&row);
    }
    page.add(&g);
    if !word.is_empty() {
        let g = adw::PreferencesGroup::builder().title(format!("{} “{word}”", t("Other words for"))).build();
        if synonyms.is_empty() {
            g.add(&adw::ActionRow::builder().title(&*t("The thesaurus does not know this word.")).build());
        }
        for syn in synonyms {
            let row = adw::ActionRow::builder().title(&syn).build();
            if let Some((a, b)) = word_range {
                let btn = gtk::Button::builder().label(&*t("Use")).valign(gtk::Align::Center).build();
                let (me, d2) = (v.clone(), d.clone());
                btn.connect_clicked(move |_| {
                    me.edit(|e| {
                        e.select(a, b);
                        e.insert(&syn, Kind::Other);
                    });
                    d2.close();
                });
                row.add_suffix(&btn);
            }
            g.add(&row);
        }
        page.add(&g);
    }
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

/// Counts for one set of paragraphs: words (core rule), characters with
/// and without spaces, sentences and paragraphs with text.
fn counts(texts: &[String]) -> (i32, usize, usize, usize, usize) {
    let words = documents_core::core_more::doc_word_count(texts);
    let (mut chars, mut no_spaces, mut sentences, mut paras) = (0usize, 0usize, 0usize, 0usize);
    for text in texts {
        if !text.trim().is_empty() {
            paras += 1;
        }
        let mut end = false;
        for c in text.chars() {
            chars += 1;
            if !c.is_whitespace() {
                no_spaces += 1;
            }
            if matches!(c, '.' | '!' | '?' | '।') {
                end = true;
            } else if end && c.is_whitespace() {
                sentences += 1;
                end = false;
            }
        }
        if end {
            sentences += 1;
        }
    }
    (words, chars, no_spaces, sentences, paras)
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
        let (words, chars, no_spaces, sentences, paras) = counts(texts);
        let g = adw::PreferencesGroup::builder().title(&*title).build();
        let rows: [(Cow<'_, str>, f64); 6] = [
            (t("Words"), f64::from(words)),
            (t("Characters"), chars as f64),
            (t("Characters without spaces"), no_spaces as f64),
            (t("Sentences"), sentences as f64),
            (t("Paragraphs"), paras as f64),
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

#[cfg(test)]
mod count_tests {
    use super::counts;

    #[test]
    fn counts_words_chars_and_sentences() {
        let texts = vec!["One two. Three!".to_string(), String::new(), "Four".to_string()];
        assert_eq!(counts(&texts), (4, 19, 17, 2, 2));
    }
}
