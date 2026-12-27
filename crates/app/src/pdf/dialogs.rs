//! The questions that the PDF view asks, and the tools for the whole file.

use crate::tf;
use crate::i18n::t;
use super::{panel, PdfView, Tool};
use crate::ui::{self, Field};
use adw::prelude::*;
use documents_core::pdf::{self, HeaderFooter};
use documents_core::pdf_annot::{self, AnnotInfo, AnnotKind, NewAnnot};
use documents_core::{pdf_a, pdf_edit, pdf_sign};
use gtk::{gio, glib};
use std::cell::RefCell;
use std::rc::Rc;
use voffice_draw::ink::Ink;

fn go(f: impl std::future::Future<Output = ()> + 'static) {
    glib::spawn_future_local(f);
}

/// Runs a tool of the core on another thread. An error shows in the bar at the bottom.
async fn work<T: Send + 'static>(v: &Rc<PdfView>, f: impl FnOnce(&[u8]) -> Result<T, String> + Send + 'static) -> Option<T> {
    v.commit_now();
    let (bytes, rev) = {
        let e = v.ed.borrow();
        (e.bytes().clone(), e.revision())
    };
    v.host.say("Working…");
    let r = gio::spawn_blocking(move || f(&bytes)).await.unwrap_or_else(|_| Err("This did not work with this file.".into()));
    if v.ed.borrow().revision() != rev {
        v.host.say("The file changed in the meantime. Do it again.");
        return None;
    }
    match r {
        Ok(t) => {
            v.host.say("");
            Some(t)
        }
        Err(e) => {
            v.host.say(&e);
            None
        }
    }
}

/// A tool that gives a new file, as one step of undo. True when it worked.
async fn change(v: &Rc<PdfView>, done: &str, f: impl FnOnce(&[u8]) -> Result<Vec<u8>, String> + Send + 'static) -> bool {
    let Some(b) = work(v, f).await else { return false };
    v.ed.borrow_mut().set(b);
    v.changed(true);
    v.host.say(done);
    true
}


// -------------------------------------------------------------------- marks

pub fn note(v: &Rc<PdfView>, p: usize, x: f32, y: f32) {
    let v = v.clone();
    go(async move {
        let t = ui::ask_words(&v.canvas, "New note", "", "Add").await;
        if let Some(t) = t.filter(|t| !t.trim().is_empty()) {
            let who = crate::word::author();
            if v.edit(|e| e.apply(|b| pdf_edit::add_note(b, p, x, y, t.trim(), &who))) {
                v.set_tool(Tool::Select);
                if let Some(p) = &*v.panel.borrow() {
                    p.show_marks();
                }
            }
        }
    });
}

pub fn text(v: &Rc<PdfView>, p: usize, x: f32, y: f32) {
    let v = v.clone();
    go(async move {
        let t = ui::ask_words(&v.canvas, "Text on the page", "", "Add").await;
        let Some(t) = t.filter(|t| !t.trim().is_empty()) else { return };
        let size = match v.width.get() as i32 {
            0..=1 => 10.0f64,
            2..=3 => 12.0,
            4..=6 => 18.0,
            _ => 28.0,
        };
        // The box is as large as its text, and stays on the page.
        let (pw, ph) = v.sizes.borrow()[p];
        let l = voffice_draw::fonts::layout(t.trim_end(), &voffice_draw::fonts::desc(Some("Helvetica"), size, false, false));
        let room = (pw * (1.0 - f64::from(x)) - 12.0).max(pw * 0.25);
        l.set_width((room * f64::from(gtk::pango::SCALE)) as i32);
        let (w, h) = voffice_draw::fonts::size(&l);
        let (w, h) = ((((w * 1.08 + 12.0) / pw) as f32).min(1.0), (((h * 1.1 + 10.0) / ph) as f32).min(1.0));
        let (x, y) = (x.min(1.0 - w).max(0.0), y.min(1.0 - h).max(0.0));
        let a = NewAnnot { kind: AnnotKind::FreeText, rect: (x, y, x + w, y + h), rgb: v.ink.get(), text: t.trim_end().into(), font_size: size as f32, width: 0.0, ..Default::default() };
        let who = crate::word::author();
        if v.edit(|e| e.add(p, &a, &who)) {
            v.set_tool(Tool::Select);
        }
    });
}

pub fn edit_mark(v: &Rc<PdfView>, m: &AnnotInfo) {
    let (v, m) = (v.clone(), m.clone());
    go(async move {
        let title = match m.kind.as_str() {
            "Text" => t("Note").into_owned(),
            "FreeText" | "FreeTextCallout" => t("Text on the page").into_owned(),
            _ => tf!("Comment on: {a}", a = t(panel::kind(&m))),
        };
        let Some(t) = ui::ask_words(&v.canvas, &title, &m.contents, "Save").await else { return };
        if t != m.contents {
            v.edit(|e| e.apply(|b| pdf_edit::edit_comment(b, m.page, m.index, Some(t.trim_end()))));
        }
    });
}

// -------------------------------------------------------------------- signature

/// A pad to sign on. The next click on a page puts the signature there.
pub fn sign(v: &Rc<PdfView>) {
    let (v, win) = (v.clone(), v.host.window());
    go(async move {
        let d = adw::AlertDialog::builder().heading(&*t("Your signature")).body(&*t("Draw it with the mouse, a pen or a finger. Then click on the page where it goes.")).close_response("cancel").default_response("ok").build();
        d.add_responses(&[("cancel", &t("Cancel")), ("picture", &t("Use a picture…")), ("clear", &t("Start again")), ("ok", &t("Use"))]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        let strokes: Rc<RefCell<Vec<Vec<(f64, f64)>>>> = Default::default();
        let pad = gtk::DrawingArea::builder().accessible_role(gtk::AccessibleRole::Img).content_width(460).content_height(170).cursor(&gtk::gdk::Cursor::from_name("crosshair", None).unwrap_or_else(|| unreachable!())).build();
        pad.add_css_class("sign-pad");
        ui::name(&pad, "Signature pad");
        let s = strokes.clone();
        pad.set_draw_func(move |_, cr, w, h| {
            cr.segment(20.0, f64::from(h) - 38.0, f64::from(w) - 20.0, f64::from(h) - 38.0, 1.0, 0xFFB8_B2A6);
            ink(cr, &s.borrow(), 2.4);
        });
        let g = gtk::GestureDrag::new();
        let (s, p) = (strokes.clone(), pad.clone());
        g.connect_drag_begin(move |g, x, y| {
            // Else the drag moves the window.
            g.set_state(gtk::EventSequenceState::Claimed);
            s.borrow_mut().push(vec![(x, y), (x + 0.1, y)]);
            p.queue_draw();
        });
        let (s, p) = (strokes.clone(), pad.clone());
        g.connect_drag_update(move |g, dx, dy| {
            if let (Some((x, y)), Some(l)) = (g.start_point(), s.borrow_mut().last_mut()) {
                l.push((x + dx, y + dy));
            }
            p.queue_draw();
        });
        pad.add_controller(g);
        d.set_extra_child(Some(&pad));
        let made = loop {
            match d.clone().choose_future(win.as_ref()).await.as_str() {
                "clear" => {
                    strokes.borrow_mut().clear();
                    pad.queue_draw();
                }
                "ok" if strokes.borrow().is_empty() => {}
                "ok" => break render(&strokes.borrow()),
                "picture" => {
                    let Some(b) = ui::pick_picture(win.clone().map(|w| w.upcast())).await else { continue };
                    match voffice_draw::pics::decode(&b) {
                        Some(i) => break Some((i.as_raw().clone(), i.width(), i.height())),
                        None => return v.host.say("Voffice cannot read this picture."),
                    }
                }
                _ => return,
            }
        };
        if let Some(p) = made {
            v.signature.replace(Some(p));
            v.set_tool(Tool::Sign);
            v.host.say("Click on the page where the signature goes.");
        }
    });
}

fn ink(cr: &gtk::cairo::Context, l: &[Vec<(f64, f64)>], width: f64) {
    cr.color(0xFF1B_2A4A);
    cr.set_line_width(width);
    cr.set_line_cap(gtk::cairo::LineCap::Round);
    cr.set_line_join(gtk::cairo::LineJoin::Round);
    for s in l {
        cr.move_to(s[0].0, s[0].1);
        // Curves through the middles of the steps look like a pen, not like a chain of lines.
        for p in s.windows(2) {
            let (a, b) = (p[0], p[1]);
            let m = ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
            let (x, y) = cr.current_point().unwrap_or(a);
            cr.curve_to(x + (a.0 - x) * 2.0 / 3.0, y + (a.1 - y) * 2.0 / 3.0, m.0 + (a.0 - m.0) * 2.0 / 3.0, m.1 + (a.1 - m.1) * 2.0 / 3.0, m.0, m.1);
        }
        let e = s[s.len() - 1];
        cr.line_to(e.0, e.1);
    }
    let _ = cr.stroke();
}

/// The drawn signature, cut to its size, as straight RGBA.
fn render(l: &[Vec<(f64, f64)>]) -> Option<(Vec<u8>, u32, u32)> {
    let all = || l.iter().flatten();
    let (x0, y0) = all().fold((f64::MAX, f64::MAX), |m, p| (m.0.min(p.0), m.1.min(p.1)));
    let (x1, y1) = all().fold((f64::MIN, f64::MIN), |m, p| (m.0.max(p.0), m.1.max(p.1)));
    let k = 3.0;
    let (w, h) = (((x1 - x0 + 8.0) * k).ceil() as i32, ((y1 - y0 + 8.0) * k).ceil() as i32);
    let mut s = gtk::cairo::ImageSurface::create(gtk::cairo::Format::ARgb32, w, h).ok()?;
    {
        let cr = gtk::cairo::Context::new(&s).ok()?;
        cr.scale(k, k);
        cr.translate(4.0 - x0, 4.0 - y0);
        ink(&cr, l, 2.4);
    }
    s.flush();
    let stride = s.stride() as usize;
    let d = s.data().ok()?;
    let mut out = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h as usize {
        for p in d[y * stride..y * stride + w as usize * 4].as_chunks::<4>().0 {
            let a = u32::from(p[3]);
            let c = |x: u8| (u32::from(x) * 255).checked_div(a).unwrap_or(0).min(255) as u8;
            out.extend([c(p[2]), c(p[1]), c(p[0]), p[3]]);
        }
    }
    Some((out, w as u32, h as u32))
}

// -------------------------------------------------------------------- pages

/// "Report.pdf" gives "Report".
fn stem(v: &PdfView) -> String {
    let n = v.host.window().and_then(|w| w.title()).map(|t| t.to_string()).unwrap_or_default();
    n.strip_suffix(".pdf").map(str::to_string).unwrap_or(n)
}

pub fn insert_file(v: &Rc<PdfView>, at: usize) {
    let v = v.clone();
    go(async move {
        let d = gtk::FileDialog::builder().title(&*t("Add pages from a PDF")).filters(&ui::filters(&[("PDF document", &["pdf"])])).build();
        let Ok(f) = d.open_future(v.host.window().as_ref()).await else { return };
        let Some(path) = f.path() else { return };
        let n = v.ed.borrow().pages();
        let done = change(&v, "The pages are in the file.", move |b| {
            let other = std::fs::read(&path).map_err(|e| e.to_string())?;
            // A file with a password only against changes still opens.
            let other = pdf::unlock(&other, "").map_err(|_| "This PDF has a password. Open it and save it without the password first.".to_string())?;
            pdf::insert_pages(b, &other, at, &[])
        });
        if done.await {
            let more = v.ed.borrow().pages() - n;
            if let Some(p) = &*v.panel.borrow() {
                p.pick(at..at + more);
            }
            v.show_page(at, 0.0);
        }
    });
}

pub fn extract(v: &Rc<PdfView>, l: Vec<usize>) {
    let v = v.clone();
    go(async move {
        let name = if l.len() == 1 { format!("{}, page {}.pdf", stem(&v), l[0] + 1) } else { format!("{}, {} pages.pdf", stem(&v), l.len()) };
        if let Some(b) = work(&v, move |b| pdf::subset(b, &l)).await {
            ui::save_bytes(v.host.window().map(|w| w.upcast()), &name, b, &v.host).await;
        }
    });
}

pub fn split(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let n = v.ed.borrow().pages();
        if n < 2 {
            return v.host.say("This file has only one page.");
        }
        let Some(a) = ui::form(&v.canvas, "Split into files", &tf!("The file has {n} pages. It stays as it is, and Voffice makes new files next to each other in a folder.", n = n), &[Field::Number("Pages in each file", 1.0, 1.0, (n - 1) as f64, 0)], "Pick a folder…").await else { return };
        let every = a[0].parse::<f64>().unwrap_or(1.0) as usize;
        let d = gtk::FileDialog::builder().title(&*t("Folder for the new files")).build();
        let Ok(f) = d.select_folder_future(v.host.window().as_ref()).await else { return };
        let Some(dir) = f.path() else { return };
        let name = stem(&v);
        let r = work(&v, move |b| {
            let l = pdf::split_every(b, every)?;
            let paths: Vec<_> = (1..=l.len()).map(|i| dir.join(format!("{name}, part {i}.pdf"))).collect();
            if let Some(p) = paths.iter().find(|p| p.exists()) {
                return Err(tf!("“{a}” is already in this folder. Pick another folder.", a = p.file_name().unwrap_or_default().to_string_lossy()));
            }
            for (p, b) in paths.iter().zip(&l) {
                voffice_files::disk::write(p, b).map_err(|e| e.to_string())?;
            }
            Ok(l.len())
        });
        if let Some(n) = r.await {
            v.host.stamp("SPLIT");
            v.host.say(&tf!("{n} files are ready.", n = n));
        }
    });
}

pub fn crop(v: &Rc<PdfView>, l: Vec<usize>) {
    let v = v.clone();
    go(async move {
        let f = |t| Field::Number(t, 0.0, 0.0, 90.0, 0);
        let n = v.ed.borrow().pages();
        let on = if l.len() == 1 { tf!("Page {a}.", a = l[0] + 1) } else { tf!("{a} pages.", a = l.len()) };
        let fields = [f("From the left, %"), f("From the top, %"), f("From the right, %"), f("From the bottom, %"), Field::Switch("All pages of the file", false)];
        let Some(a) = ui::form(&v.canvas, "Crop", &tf!("{on} The cut parts are hidden, but they stay in the file. Someone else can bring them back.", on = on), &fields, "Crop").await else { return };
        let c: Vec<f32> = a[..4].iter().map(|x| x.parse::<f32>().unwrap_or(0.0) / 100.0).collect();
        let l = if a[4].is_empty() { l } else { (0..n).collect() };
        if c.iter().any(|c| *c > 0.0) {
            v.edit(|e| e.apply(|b| pdf_edit::crop(b, &l, c[0], c[1], c[2], c[3])));
        }
    });
}

// -------------------------------------------------------------------- the whole file

pub fn numbers(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let places = ["Top left", "Top centre", "Top right", "Bottom left", "Bottom centre", "Bottom right"].map(String::from).to_vec();
        let looks = ["1", "Page 1", "1 / 9", "Page 1 of 9"].map(String::from).to_vec();
        let fields = [Field::Pick("Place", places, 4), Field::Pick("Look", looks, 0), Field::Number("Number on the first page", 1.0, -9999.0, 99999.0, 0), Field::Switch("Not on the first page", false)];
        let Some(a) = ui::form(&v.canvas, "Page numbers", "", &fields, "Add").await else { return };
        let mut hf = HeaderFooter { first_number: a[2].parse::<f64>().unwrap_or(1.0) as i64, ..Default::default() };
        let look = ["{page}", "Page {page}", "{page} / {pages}", "Page {page} of {pages}"][a[1].parse::<usize>().unwrap_or(0).min(3)];
        hf.places[a[0].parse::<usize>().unwrap_or(4).min(5)] = look.into();
        let n = v.ed.borrow().pages();
        if !a[3].is_empty() {
            if n < 2 {
                return v.host.say("This file has only one page.");
            }
            hf.pages = (1..n).collect();
        }
        change(&v, "The pages have numbers.", move |b| pdf::header_footer(b, &hf)).await;
    });
}

pub fn header(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let fields = ["Top left", "Top centre", "Top right", "Bottom left", "Bottom centre", "Bottom right"].map(|t| Field::Text(t, String::new()));
        let Some(a) = ui::form(&v.canvas, "Header and footer", "Write {page} for the page number, {pages} for the number of pages, and {date} for today.", &fields, "Add").await else { return };
        if a.iter().all(|t| t.trim().is_empty()) {
            return;
        }
        let date = glib::DateTime::now_local().and_then(|d| d.format("%x")).map(|d| d.to_string()).unwrap_or_default();
        let mut hf = HeaderFooter { first_number: 1, date, ..Default::default() };
        a.into_iter().enumerate().take(6).for_each(|(i, t)| hf.places[i] = t);
        change(&v, "The header and the footer are on all pages.", move |b| pdf::header_footer(b, &hf)).await;
    });
}

pub fn watermark(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let Some(a) = ui::form(&v.canvas, "Watermark", "A large, light text across each page.", &[Field::Text("Text", "DRAFT".into())], "Add").await else { return };
        let t = a[0].trim().to_string();
        if !t.is_empty() {
            change(&v, "The watermark is on all pages.", move |b| pdf::watermark(b, &t)).await;
        }
    });
}

pub fn optimise(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let before = v.ed.borrow().bytes().len();
        let Some(b) = work(&v, pdf::optimize).await else { return };
        let after = b.len();
        if after >= before {
            return v.host.say("This file is already as small as Voffice can make it.");
        }
        v.ed.borrow_mut().set(b);
        v.changed(false);
        v.host.stamp("SMALLER");
        v.host.say(&tf!("{a} instead of {b}. Save the file to keep this.", a = glib::format_size(after as u64), b = glib::format_size(before as u64)));
    });
}

pub fn flatten(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let fields = [Field::Switch("Also the form fields", false)];
        let Some(a) = ui::form(&v.canvas, "Fix the marks on the pages", "Drawings, highlights and text become a part of the pages. After this, nobody can move, change or delete them one by one.", &fields, "Fix").await else { return };
        let forms = !a[0].is_empty();
        change(&v, "The marks are a part of the pages now.", move |b| pdf_annot::flatten_annots(b, &[], forms)).await;
    });
}

pub fn archive(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let name = stem(&v);
        let title = name.clone();
        let Some((b, r)) = work(&v, move |b| {
            let m = pdf_edit::metadata(b)?;
            let get = |k: &str| m.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
            let t = get("Title");
            pdf_a::convert_pdfa(b, if t.is_empty() { &title } else { &t }, &get("Author"))
        }).await else { return };
        if !r.compliant {
            let mut why = r.issues.iter().take(6).map(|i| format!("• {i}")).collect::<Vec<_>>().join("\n");
            if !r.unembedded_fonts.is_empty() {
                why = tf!("{why}\n\nFonts that are not in the file: {a}.", why = why, a = r.unembedded_fonts.join(", "));
            }
            return ui::tell(&v.canvas, "This file cannot become PDF/A", &why).await;
        }
        ui::save_bytes(v.host.window().map(|w| w.upcast()), &format!("{name}, archive.pdf"), b, &v.host).await;
    });
}

pub fn metadata(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        let bytes = v.ed.borrow().bytes().clone();
        let m = pdf_edit::metadata(&bytes).unwrap_or_default();
        let get = |k: &str| m.iter().find(|x| x.0 == k).map(|x| x.1.clone()).unwrap_or_default();
        let fields = [Field::Text("Title", get("Title")), Field::Text("Author", get("Author")), Field::Text("Subject", get("Subject")), Field::Text("Keywords", get("Keywords"))];
        let program = Some(get("Creator")).filter(|c| !c.is_empty()).map(|c| tf!("Made with {c}.", c = c)).unwrap_or_default();
        let Some(a) = ui::form(&v.canvas, "Title and author", &program, &fields, "Save").await else { return };
        v.edit(|e| e.apply(|b| pdf_edit::set_metadata(b, &a[0], &a[1], &a[2], &a[3])));
    });
}

pub fn verify(v: &Rc<PdfView>) {
    let v = v.clone();
    go(async move {
        if v.ed.borrow().can_undo() {
            return ui::tell(&v.canvas, "Save the file first", "A signature is for the file on the disk. This file has changes that are not saved.").await;
        }
        let Some(l) = work(&v, pdf_sign::verify).await else { return };
        if l.is_empty() {
            return ui::tell(&v.canvas, "No digital signature", "This file has no digital signature. A drawn signature is only a picture, so Voffice cannot check it.").await;
        }
        let d = adw::Dialog::builder().title(&*t("Signatures")).content_width(460).build();
        let page = adw::PreferencesPage::new();
        for s in &l {
            let good = s.digest_ok && s.signature_ok;
            let g = adw::PreferencesGroup::builder().title(glib::markup_escape_text(&if s.signer_cn.is_empty() { t("Signature") } else { s.signer_cn.as_str().into() })).build();
            let what = match (good, s.later_changes) {
                (false, _) => "This part of the file was changed after the signature, or the signature is damaged.",
                (true, true) => "The signed part is unchanged. Something was added to the file later.",
                (true, false) => "The file is unchanged since the signature.",
            };
            let mut rows = vec![(if good { "Not changed" } else { "Do not trust this" }, t(what).into_owned())];
            rows.push(("Signed on", s.signing_time.clone()));
            rows.push(("Mail", s.signer_email.clone()));
            rows.push(("Reason", s.reason.clone()));
            rows.push(("Place", s.location.clone()));
            rows.push(("Certificate from", if s.self_signed { t("The signer made it. Nobody else confirms the name.").into_owned() } else { tf!("{a} (Voffice does not check this authority)", a = s.cert.issuer_cn) }));
            for (i, (name, x)) in rows.iter().filter(|r| !r.1.trim().is_empty()).enumerate() {
                let r = adw::ActionRow::builder().title(&*t(name)).subtitle(glib::markup_escape_text(x)).build();
                if i == 0 {
                    let m = gtk::Image::from_icon_name(if good { "emblem-ok-symbolic" } else { "dialog-warning-symbolic" });
                    m.add_css_class(if good { "success" } else { "error" });
                    r.add_prefix(&m);
                }
                g.add(&r);
            }
            page.add(&g);
        }
        let t = adw::ToolbarView::builder().content(&page).build();
        t.add_top_bar(&adw::HeaderBar::new());
        d.set_child(Some(&t));
        d.present(Some(&v.canvas));
    });
}
