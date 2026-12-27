//! Pages on paper become a PDF: photos of them, or a scanner. The core finds the edges of the paper, makes it straight and
//! clean, and writes the PDF. Tesseract, when it is there, gives the words, so that one can search the PDF.

use crate::i18n::t;
use crate::{brand, library, ui, window};
use adw::prelude::*;
use documents_core::imaging::{process, EditParams, Rgba, ScanFilter};
use documents_core::pdf::{OcrLine, ScanPageSize, ScanPdf};
use documents_core::scan_export;
use gtk::{cairo, gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use voffice_draw::ink::Ink;
use voffice_files::{devices, Content};

const FILTERS: [(ScanFilter, &str); 6] = [
    (ScanFilter::Original, "As it is"),
    (ScanFilter::CleanPaper, "Clean paper"),
    (ScanFilter::MagicColor, "Clear colours"),
    (ScanFilter::BlackWhite, "Black and white"),
    (ScanFilter::Gray, "Grey"),
    (ScanFilter::Whiteboard, "Whiteboard"),
];

/// The long side of the picture on the screen. The PDF gets the whole picture.
const SHOWN: usize = 1400;
/// The most pages that wait here. Each one is a picture in memory.
const MOST: usize = 200;

struct Page {
    id: u64,
    /// The photo, not changed.
    first: Arc<Rgba>,
    edit: EditParams,
    /// Dots per inch, for a page from a scanner.
    dpi: u32,
    /// The page as it will be, small.
    shown: Option<Rc<Shot>>,
}

pub struct Scan {
    win: adw::Window,
    app: adw::Application,
    pages: RefCell<Vec<Page>>,
    at: Cell<usize>,
    next: Cell<u64>,
    list: gtk::ListBox,
    stack: gtk::Stack,
    view: gtk::DrawingArea,
    /// The corners show on the first photo, to move them.
    edges: gtk::ToggleButton,
    filter: gtk::DropDown,
    straight: gtk::ToggleButton,
    tools: gtk::Box,
    words: gtk::CheckButton,
    size: gtk::DropDown,
    make: gtk::Button,
    text: gtk::Button,
    note: gtk::Label,
    /// The same words under the name of the window, for when there are no pages.
    title: adw::WindowTitle,
    /// The corner under the mouse button.
    held: Cell<Option<usize>>,
    /// The corner that the arrow keys move.
    corner: Cell<usize>,
    /// The small first photo of the page now, for the corners: the page, its turn and the picture.
    photo: RefCell<Option<(u64, i32, Rc<Shot>)>>,
    quiet: Cell<bool>,
    busy: Cell<u32>,
}

thread_local! {
    static OPEN: RefCell<Option<Rc<Scan>>> = const { RefCell::new(None) };
}

/// Shows the window for pages on paper; there is one.
pub fn show(app: &adw::Application) {
    let s = OPEN.with(|o| o.borrow().clone()).unwrap_or_else(|| {
        let s = Scan::new(app);
        OPEN.with(|o| o.replace(Some(s.clone())));
        s
    });
    s.win.present();
}

/// Adds pictures from files, for a test and for a drop.
pub fn add_files(app: &adw::Application, files: Vec<PathBuf>) {
    show(app);
    if let Some(s) = OPEN.with(|o| o.borrow().clone()) {
        s.add(files);
    }
}

fn icon(icon: &str, tip: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(&*t(tip)).css_classes(["flat"]).build();
    ui::name(&b, tip);
    b
}

fn small(p: &Rgba, most: usize) -> Rgba {
    let k = most as f64 / p.w.max(p.h).max(1) as f64;
    if k >= 1.0 {
        return p.clone();
    }
    let (w, h) = (((p.w as f64 * k) as u32).max(1), ((p.h as f64 * k) as u32).max(1));
    match image::RgbaImage::from_raw(p.w as u32, p.h as u32, p.data.clone()) {
        Some(i) => Rgba::from_vec(w as usize, h as usize, image::imageops::thumbnail(&i, w, h).into_raw()),
        None => p.clone(),
    }
}

/// A picture for the screen: for the list, and to draw.
struct Shot {
    texture: gdk::Texture,
    surface: Option<cairo::ImageSurface>,
    w: f64,
    h: f64,
}

fn shot(p: Rgba) -> Rc<Shot> {
    let (w, h, row) = (p.w as i32, p.h as i32, p.w * 4);
    let img = image::RgbaImage::from_raw(p.w as u32, p.h as u32, p.data).unwrap_or_default();
    let surface = voffice_draw::pics::surface(&img);
    let texture = gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::R8g8b8a8, &glib::Bytes::from_owned(img.into_raw()), row).upcast();
    Rc::new(Shot { texture, surface, w: f64::from(w), h: f64::from(h) })
}

fn jpeg(p: &Rgba) -> Result<Vec<u8>, String> {
    let rgb: Vec<u8> = p.data.as_chunks::<4>().0.iter().flat_map(|c| [c[0], c[1], c[2]]).collect();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode(&rgb, p.w as u32, p.h as u32, image::ExtendedColorType::Rgb8).map_err(|e| e.to_string())?;
    Ok(out)
}

impl Scan {
    fn new(app: &adw::Application) -> Rc<Scan> {
        let win = adw::Window::builder().application(app).title(&*t("Pages from paper")).default_width(1000).default_height(760).width_request(300).height_request(240).build();
        let title = adw::WindowTitle::new(&t("Pages from paper"), "");
        let bar = adw::HeaderBar::builder().title_widget(&title).build();
        let add = gtk::Button::builder().label(&*t("Add photos…")).build();
        bar.pack_start(&add);
        let scan = gtk::Button::builder().label(&*t("Scan…")).tooltip_text(&*t("Take a page from a scanner")).build();
        bar.pack_start(&scan);
        let make = gtk::Button::builder().label(&*t("Make a PDF…")).css_classes(["suggested-action"]).build();
        bar.pack_end(&make);
        let text = gtk::Button::builder().label(&*t("Get the text")).tooltip_text(&*t("Reads the words and opens them as a document")).build();
        bar.pack_end(&text);

        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
        list.add_css_class("scan-list");
        ui::name(&list, "Pages");
        let side = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).width_request(130).build();
        side.add_css_class("desk");
        let view = gtk::DrawingArea::builder().focusable(true).hexpand(true).vexpand(true).accessible_role(gtk::AccessibleRole::Img).build();
        view.add_css_class("desk");

        let tools = gtk::Box::builder().spacing(4).build();
        tools.add_css_class("format-bar");
        let filter = gtk::DropDown::from_strings(&FILTERS.map(|f| t(f.1).into_owned()).iter().map(String::as_str).collect::<Vec<_>>());
        ui::name(&filter, "Filter");
        let edges = gtk::ToggleButton::builder().label(&*t("Edges")).tooltip_text(&*t("Move the four corners to the corners of the paper. With the keyboard: Space for the next corner, arrows to move it.")).css_classes(["flat"]).build();
        let straight = gtk::ToggleButton::builder().label(&*t("Straighten")).tooltip_text(&*t("Makes the lines of text level")).css_classes(["flat"]).build();
        let turn = icon("object-rotate-right-symbolic", "Turn the page");
        let (up, down, gone) = (icon("go-up-symbolic", "Move the page up"), icon("go-down-symbolic", "Move the page down"), icon("user-trash-symbolic", "Remove the page"));
        for w in [filter.upcast_ref::<gtk::Widget>(), edges.upcast_ref(), straight.upcast_ref(), turn.upcast_ref(), ui::separator().upcast_ref(), up.upcast_ref(), down.upcast_ref(), gone.upcast_ref()] {
            tools.append(w);
        }
        let foot = gtk::Box::builder().spacing(12).build();
        foot.add_css_class("folio-bar");
        let note = gtk::Label::builder().hexpand(true).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        note.add_css_class("folio");
        let words = gtk::CheckButton::builder().label(&*t("Text that one can search")).build();
        let reader = devices::have("tesseract");
        words.set_active(reader);
        words.set_sensitive(reader);
        text.set_sensitive(reader);
        if !reader {
            let tip = t("Install Tesseract with your software manager, and Voffice can read the words.");
            words.set_tooltip_text(Some(&tip));
            text.set_tooltip_text(Some(&tip));
        }
        let size = gtk::DropDown::from_strings(&["A4", "Letter", &t("As the picture")]);
        ui::name(&size, "Size of the paper");
        let american = std::env::var("LC_PAPER").or_else(|_| std::env::var("LANG")).is_ok_and(|l| l.contains("_US") || l.contains("_CA"));
        size.set_selected(u32::from(american));
        foot.append(&note);
        foot.append(&words);
        foot.append(&size);

        let sheet = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sheet.append(&ui::sideways(&tools, "Page tools"));
        let both = gtk::Paned::builder().start_child(&side).end_child(&view).resize_start_child(false).shrink_start_child(false).position(150).vexpand(true).build();
        sheet.append(&both);
        sheet.append(&foot);
        let empty = adw::StatusPage::builder().title(&*t("Paper in, PDF out")).description(&*t("Add photos of your pages, or drop them here. Voffice finds the edges of the paper and makes the page clean and straight.")).paintable(&brand_picture()).build();
        let first = gtk::Button::builder().label(&*t("Add photos…")).halign(gtk::Align::Center).css_classes(["pill", "suggested-action"]).build();
        empty.set_child(Some(&first));
        empty.add_css_class("paper");
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&sheet, Some("pages"));
        let tv = adw::ToolbarView::builder().content(&stack).build();
        tv.add_top_bar(&bar);
        win.set_content(Some(&tv));

        let s = Rc::new(Scan {
            win, app: app.clone(),
            pages: RefCell::default(), at: Cell::new(0), next: Cell::new(1),
            list, stack, view, edges, filter, straight, tools, words, size, make, text, note, title,
            held: Cell::new(None), corner: Cell::new(0), photo: RefCell::new(None), quiet: Cell::new(false), busy: Cell::new(0),
        });
        let me = Rc::downgrade(&s);
        ui::on_click(&add, &me, Scan::pick);
        ui::on_click(&first, &me, Scan::pick);
        ui::on_click(&scan, &me, Scan::from_scanner);
        ui::on_click(&s.make, &me, |s| s.finish(false));
        ui::on_click(&s.text, &me, |s| s.finish(true));
        ui::on_click(&turn, &me, |s| s.change(|e| {
            // The corners turn with the photo.
            let c = e.corners.map(|(x, y)| (1.0 - y, x));
            e.corners = [c[3], c[0], c[1], c[2]];
            e.rotation = (e.rotation + 90) % 360;
        }));
        ui::on_click(&up, &me, |s| s.move_page(-1));
        ui::on_click(&down, &me, |s| s.move_page(1));
        ui::on_click(&gone, &me, Scan::remove);
        let m = me.clone();
        s.edges.connect_toggled(move |_| _ = m.upgrade().inspect(|s| {
            s.view.grab_focus();
            s.view.queue_draw();
        }));
        let m = me.clone();
        s.filter.connect_selected_notify(move |d| {
            if let Some(s) = m.upgrade().filter(|s| !s.quiet.get()) {
                s.change(|e| e.filter = FILTERS[(d.selected() as usize).min(FILTERS.len() - 1)].0);
            }
        });
        let m = me.clone();
        s.straight.connect_toggled(move |b| {
            if let Some(s) = m.upgrade().filter(|s| !s.quiet.get()) {
                s.change(|e| e.deskew = b.is_active());
            }
        });
        let m = me.clone();
        s.list.connect_row_selected(move |_, r| {
            if let (Some(s), Some(r)) = (m.upgrade().filter(|s| !s.quiet.get()), r) {
                s.at.set(r.index() as usize);
                s.sync();
            }
        });
        let m = me.clone();
        s.view.set_draw_func(move |_, cr, w, h| {
            if let Some(s) = m.upgrade() {
                s.draw(cr, f64::from(w), f64::from(h));
            }
        });
        s.connect_corners();
        let drop = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
        let m = me.clone();
        drop.connect_drop(move |_, v, _, _| {
            let (Some(s), Ok(l)) = (m.upgrade(), v.get::<gdk::FileList>()) else { return false };
            s.add(l.files().iter().filter_map(|f| f.path()).collect());
            true
        });
        s.win.add_controller(drop);
        let m = me.clone();
        s.win.connect_close_request(move |w| {
            let Some(s) = m.upgrade().filter(|s| !s.pages.borrow().is_empty()) else {
                OPEN.with(|o| o.take());
                return glib::Propagation::Proceed;
            };
            let w = w.clone();
            glib::spawn_future_local(async move {
                let a = [("cancel", &*t("Cancel").into_owned(), adw::ResponseAppearance::Default), ("ok", &*t("Throw away").into_owned(), adw::ResponseAppearance::Destructive)].map(|(a, b, c)| (a, b.to_string(), c));
                let a: Vec<(&str, &str, adw::ResponseAppearance)> = a.iter().map(|(x, y, z)| (*x, y.as_str(), *z)).collect();
                if ui::choose(&w, &t("Throw these pages away?"), &t("They are not in a PDF yet. Your photos stay where they are."), &a).await == "ok" {
                    s.pages.borrow_mut().clear();
                    w.close();
                }
            });
            glib::Propagation::Stop
        });
        s.sync();
        s
    }

    fn say(&self, text: &str) {
        self.note.set_label(text);
        self.title.set_subtitle(if self.busy.get() > 0 { text } else { "" });
    }

    /// Work that goes on: +1 at its start, -1 at its end.
    fn work(&self, by: i32) {
        self.busy.set(self.busy.get().saturating_add_signed(by));
        self.sync_buttons();
    }

    fn sync_buttons(&self) {
        let ready = !self.pages.borrow().is_empty() && self.busy.get() == 0;
        self.make.set_sensitive(ready);
        self.text.set_sensitive(ready && devices::have("tesseract"));
        self.tools.set_sensitive(!self.pages.borrow().is_empty());
    }

    /// Shows the page now and its settings.
    fn sync(&self) {
        let n = self.pages.borrow().len();
        self.at.set(self.at.get().min(n.saturating_sub(1)));
        self.stack.set_visible_child_name(if n == 0 { "empty" } else { "pages" });
        self.make.set_visible(n > 0);
        self.text.set_visible(n > 0);
        self.quiet.set(true);
        if let Some(p) = self.pages.borrow().get(self.at.get()) {
            self.filter.set_selected(FILTERS.iter().position(|f| f.0 == p.edit.filter).unwrap_or(0) as u32);
            self.straight.set_active(p.edit.deskew);
            self.view.update_property(&[gtk::accessible::Property::Label(&format!("{} {} / {n}", t("Page"), self.at.get() + 1))]);
        }
        self.list.select_row(self.list.row_at_index(self.at.get() as i32).as_ref());
        self.quiet.set(false);
        if self.busy.get() == 0 {
            self.say(&if n == 0 { String::new() } else { format!("{} {} / {n}", t("Page"), self.at.get() + 1) });
        }
        self.sync_buttons();
        self.view.queue_draw();
    }

    /// Makes the list at the side again.
    fn fill(&self) {
        self.quiet.set(true);
        self.list.remove_all();
        for (i, p) in self.pages.borrow().iter().enumerate() {
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
            let pic = gtk::Picture::builder().height_request(120).can_shrink(true).content_fit(gtk::ContentFit::Contain).build();
            pic.set_paintable(p.shown.as_ref().map(|s| &s.texture));
            b.append(&pic);
            let l = gtk::Label::new(Some(&(i + 1).to_string()));
            l.add_css_class("folio");
            b.append(&l);
            let row = gtk::ListBoxRow::builder().child(&b).css_classes(["page-thumb"]).build();
            ui::name(&row, &format!("{} {}", t("Page"), i + 1));
            self.list.append(&row);
        }
        self.quiet.set(false);
        self.sync();
    }

    fn pick(self: &Rc<Self>) {
        let s = self.clone();
        glib::spawn_future_local(async move {
            let d = gtk::FileDialog::builder().title(&*t("Add photos")).filters(&ui::filters(&[("Pictures", ui::PICTURES)])).build();
            if let Ok(l) = d.open_multiple_future(Some(&s.win)).await {
                s.add(l.iter::<gio::File>().flatten().filter_map(|f| f.path()).collect());
            }
        });
    }

    fn add(self: &Rc<Self>, files: Vec<PathBuf>) {
        let s = self.clone();
        self.work(1);
        glib::spawn_future_local(async move {
            let mut bad = Vec::new();
            for f in files {
                if s.pages.borrow().len() >= MOST {
                    s.say(&t("There is no room for more pages. Make a PDF from these first."));
                    break;
                }
                let name = f.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                s.say(&t("Getting {name}…").replace("{name}", &name));
                let r = gio::spawn_blocking(move || std::fs::read(&f).ok().as_deref().and_then(voffice_draw::pics::decode).map(|i| read(i, true))).await;
                match r {
                    Ok(Some((p, e))) => s.put(p, e, 0).await,
                    _ => bad.push(name),
                }
            }
            s.work(-1);
            s.sync();
            if !bad.is_empty() {
                ui::tell(&s.win, &t("Some files are no pictures"), &bad.join("\n")).await;
            }
        });
    }

    /// Puts a page behind the others.
    async fn put(self: &Rc<Self>, first: Rgba, edit: EditParams, dpi: u32) {
        let id = self.next.replace(self.next.get() + 1);
        let first = Arc::new(first);
        self.pages.borrow_mut().push(Page { id, first, edit, dpi, shown: None });
        self.at.set(self.pages.borrow().len() - 1);
        self.make_shown(id).await;
        self.fill();
    }

    /// Makes the small picture of a page as it will be.
    async fn make_shown(self: &Rc<Self>, id: u64) {
        loop {
            let Some((first, edit)) = self.pages.borrow().iter().find(|p| p.id == id).map(|p| (p.first.clone(), p.edit)) else { return };
            let r = gio::spawn_blocking(move || process(&small(&first, SHOWN), &EditParams { max_side: SHOWN, ..edit })).await;
            let mut l = self.pages.borrow_mut();
            let Some(p) = l.iter_mut().find(|p| p.id == id) else { return };
            if let Ok(r) = r {
                p.shown = Some(shot(r));
            }
            // The settings changed while this one was made.
            if p.edit == edit {
                return;
            }
        }
    }

    /// Changes the settings of the page now.
    fn change(self: &Rc<Self>, f: impl FnOnce(&mut EditParams)) {
        let id = {
            let mut l = self.pages.borrow_mut();
            let Some(p) = l.get_mut(self.at.get()) else { return };
            f(&mut p.edit);
            p.id
        };
        let s = self.clone();
        self.view.queue_draw();
        self.work(1);
        glib::spawn_future_local(async move {
            s.make_shown(id).await;
            s.work(-1);
            s.fill();
        });
    }

    fn move_page(&self, by: isize) {
        let at = self.at.get();
        let to = at.saturating_add_signed(by);
        if to != at && to < self.pages.borrow().len() {
            self.pages.borrow_mut().swap(at, to);
            self.at.set(to);
            self.fill();
        }
    }

    fn remove(self: &Rc<Self>) {
        if self.at.get() < self.pages.borrow().len() {
            self.pages.borrow_mut().remove(self.at.get());
            self.fill();
        }
    }

    // ---------------------------------------------------------------- the picture and its corners

    /// The place of the picture in the view.
    fn place(&self, pw: f64, ph: f64) -> (f64, f64, f64, f64) {
        let (w, h) = (f64::from(self.view.width()), f64::from(self.view.height()));
        let k = ((w - 48.0) / pw).min((h - 48.0) / ph).max(0.01);
        ((w - pw * k) / 2.0, (h - ph * k) / 2.0, pw * k, ph * k)
    }

    /// The first photo of the page now, turned as the page is.
    fn first(&self) -> Option<Rc<Shot>> {
        let l = self.pages.borrow();
        let p = l.get(self.at.get())?;
        if let Some((id, turn, t)) = &*self.photo.borrow() {
            if (*id, *turn) == (p.id, p.edit.rotation) {
                return Some(t.clone());
            }
        }
        let t = shot(process(&small(&p.first, SHOWN), &EditParams { rotation: p.edit.rotation, ..Default::default() }));
        self.photo.replace(Some((p.id, p.edit.rotation, t.clone())));
        Some(t)
    }

    fn draw(&self, cr: &cairo::Context, _: f64, _: f64) {
        let edges = self.edges.is_active();
        let shown = if edges { self.first() } else { self.pages.borrow().get(self.at.get()).and_then(|p| p.shown.clone()) };
        let Some(pic) = shown else { return };
        let b = self.place(pic.w, pic.h);
        cr.fill_rect(b.0, b.1 + 1.0, b.2, b.3 + 2.0, 0x2400_0000);
        if let Some(s) = &pic.surface {
            cr.saved(|cr| {
                cr.translate(b.0, b.1);
                cr.scale(b.2 / pic.w, b.3 / pic.h);
                let _ = cr.set_source_surface(s, 0.0, 0.0);
                let _ = cr.paint();
            });
        }
        if !edges {
            return;
        }
        let Some(c) = self.pages.borrow().get(self.at.get()).map(|p| p.edit.corners) else { return };
        let q = c.map(|(x, y)| (b.0 + f64::from(x) * b.2, b.1 + f64::from(y) * b.3));
        let red = 0xFF00_0000 | brand::now(brand::RED);
        // What is outside of the paper is darker.
        cr.new_path();
        cr.rectangle(b.0, b.1, b.2, b.3);
        cr.move_to(q[0].0, q[0].1);
        q[1..].iter().for_each(|p| cr.line_to(p.0, p.1));
        cr.close_path();
        cr.set_fill_rule(cairo::FillRule::EvenOdd);
        cr.color(0x7000_0000);
        let _ = cr.fill();
        for i in 0..4 {
            let (p, n) = (q[i], q[(i + 1) % 4]);
            cr.segment(p.0, p.1, n.0, n.1, 2.0, red);
        }
        for (i, p) in q.into_iter().enumerate() {
            let r = if i == self.corner.get() && self.view.has_focus() { 13.0 } else { 9.0 };
            for (r, c) in [(r, red), (6.0, 0xFFFF_FFFF)] {
                cr.new_path();
                cr.arc(p.0, p.1, r, 0.0, std::f64::consts::TAU);
                cr.color(c);
                let _ = cr.fill();
            }
        }
    }

    fn connect_corners(self: &Rc<Self>) {
        let g = gtk::GestureDrag::new();
        let me = Rc::downgrade(self);
        g.connect_drag_begin(move |_, x, y| {
            let Some(s) = me.upgrade().filter(|s| s.edges.is_active()) else { return };
            let Some(pic) = s.first() else { return };
            let b = s.place(pic.w, pic.h);
            let Some(c) = s.pages.borrow().get(s.at.get()).map(|p| p.edit.corners) else { return };
            let far = |p: (f32, f32)| (b.0 + f64::from(p.0) * b.2 - x).hypot(b.1 + f64::from(p.1) * b.3 - y);
            let near = (0..4).min_by(|i, k| far(c[*i]).total_cmp(&far(c[*k])));
            s.held.set(near.filter(|i| far(c[*i]) < 40.0));
            s.corner.set(s.held.get().unwrap_or(s.corner.get()));
        });
        let me = Rc::downgrade(self);
        let drag = move |g: &gtk::GestureDrag, end: bool| {
            let Some(s) = me.upgrade() else { return };
            let (Some(i), Some((x, y)), Some((dx, dy))) = (s.held.get(), g.start_point(), g.offset()) else { return };
            let Some(pic) = s.first() else { return };
            let b = s.place(pic.w, pic.h);
            let to = ((((x + dx - b.0) / b.2).clamp(0.0, 1.0)) as f32, (((y + dy - b.1) / b.3).clamp(0.0, 1.0)) as f32);
            if end {
                s.held.set(None);
                s.change(|e| e.corners[i] = to);
            } else {
                if let Some(p) = s.pages.borrow_mut().get_mut(s.at.get()) {
                    p.edit.corners[i] = to;
                }
                s.view.queue_draw();
            }
        };
        let d = Rc::new(drag);
        let d2 = d.clone();
        g.connect_drag_update(move |g, _, _| d(g, false));
        g.connect_drag_end(move |g, _, _| d2(g, true));
        self.view.add_controller(g);
        let keys = gtk::EventControllerKey::new();
        let me = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, m| {
            let Some(s) = me.upgrade().filter(|s| s.edges.is_active()) else { return glib::Propagation::Proceed };
            let step = if m.contains(gdk::ModifierType::SHIFT_MASK) { 0.05 } else { 0.005 };
            let (dx, dy) = match key {
                gdk::Key::space => {
                    s.corner.set((s.corner.get() + 1) % 4);
                    s.view.queue_draw();
                    return glib::Propagation::Stop;
                }
                gdk::Key::Left => (-step, 0.0),
                gdk::Key::Right => (step, 0.0),
                gdk::Key::Up => (0.0, -step),
                gdk::Key::Down => (0.0, step),
                _ => return glib::Propagation::Proceed,
            };
            s.change(|e| {
                let c = &mut e.corners[s.corner.get()];
                *c = ((c.0 + dx).clamp(0.0, 1.0), (c.1 + dy).clamp(0.0, 1.0));
            });
            glib::Propagation::Stop
        });
        self.view.add_controller(keys);
    }

    // ---------------------------------------------------------------- scanner

    fn from_scanner(self: &Rc<Self>) {
        let s = self.clone();
        glib::spawn_future_local(async move {
            if !devices::have("scanimage") {
                ui::tell(&s.win, &t("No program for scanners"), &t("Voffice uses SANE for scanners. Install “sane-utils” or “sane-backends” with your software manager.")).await;
                return;
            }
            s.work(1);
            s.say(&t("Looking for scanners…"));
            let found = gio::spawn_blocking(devices::scanners).await.unwrap_or_else(|_| Err(String::new()));
            s.work(-1);
            s.sync();
            let list = match found {
                Ok(l) if !l.is_empty() => l,
                Ok(_) => return ui::tell(&s.win, &t("No scanner found"), &t("Look if the scanner is on and has its cable or network.")).await,
                Err(e) => return ui::tell(&s.win, &t("No scanner found"), &e).await,
            };
            let group = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
            let combo = |title: &str, all: &[&str], at: u32| {
                let r = adw::ComboRow::builder().title(&*t(title)).model(&ui::texts(all)).selected(at).build();
                group.append(&r);
                r
            };
            let which = combo("Scanner", &list.iter().map(|l| l.1.as_str()).collect::<Vec<_>>(), 0);
            let dots = ["150", "300", "600"];
            let dpi = combo("Dots per inch", &dots, 1);
            let d = adw::AlertDialog::builder().heading(&*t("Scan a page")).body(&*t("Put the page in the scanner.")).extra_child(&group).default_response("ok").close_response("cancel").build();
            d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("Scan"))]);
            d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
            if d.choose_future(Some(&s.win)).await != "ok" {
                return;
            }
            let device = list[(which.selected() as usize).min(list.len() - 1)].0.clone();
            let dpi: u32 = dots[(dpi.selected() as usize).min(2)].parse().unwrap_or(300);
            s.work(1);
            s.say(&t("The scanner works…"));
            let r = gio::spawn_blocking(move || devices::scan(&device, dpi).and_then(|b| voffice_draw::pics::decode(&b).map(|i| read(i, false)).ok_or_else(|| "The scanner gave no picture.".to_string()))).await;
            match r.unwrap_or_else(|_| Err(String::new())) {
                Ok((p, e)) => s.put(p, e, dpi).await,
                Err(e) => ui::tell(&s.win, &t("The page was not scanned"), &e).await,
            }
            s.work(-1);
            s.sync();
        });
    }

    // ---------------------------------------------------------------- the end

    /// Makes the PDF, or a document with the words.
    fn finish(self: &Rc<Self>, text: bool) {
        let s = self.clone();
        glib::spawn_future_local(async move {
            let mut path = None;
            if !text {
                let name = glib::DateTime::now_local().ok().and_then(|d| d.format("%Y-%m-%d").ok()).map(|d| format!("{} {d}.pdf", t("Pages"))).unwrap_or_else(|| "Pages.pdf".into());
                let d = gtk::FileDialog::builder().title(&*t("Make a PDF")).filters(&ui::filters(&[("PDF document", &["pdf"])])).initial_name(name).build();
                let Ok(f) = d.save_future(Some(&s.win)).await else { return };
                let Some(mut p) = f.path() else { return };
                if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("pdf")) {
                    p = PathBuf::from(format!("{}.pdf", p.display()));
                }
                path = Some(p);
            }
            let read_words = text || s.words.is_active();
            let size = [ScanPageSize::A4, ScanPageSize::Letter, ScanPageSize::Fit][(s.size.selected() as usize).min(2)];
            let pages: Vec<(Arc<Rgba>, EditParams, u32)> = s.pages.borrow().iter().map(|p| (p.first.clone(), p.edit, p.dpi)).collect();
            s.work(1);
            let mut pdf = ScanPdf::new();
            let mut all: Vec<Vec<OcrLine>> = Vec::new();
            let mut fault = None;
            let langs = if read_words { gio::spawn_blocking(|| languages(&devices::reading_languages())).await.unwrap_or_default() } else { Vec::new() };
            for (i, (first, edit, dpi)) in pages.iter().cloned().enumerate() {
                s.say(&t("Page {i} of {n}…").replace("{i}", &(i + 1).to_string()).replace("{n}", &pages.len().to_string()));
                let langs = langs.clone();
                let r = gio::spawn_blocking(move || -> Result<_, String> {
                    let j = jpeg(&process(&first, &edit))?;
                    let lines = if read_words { scan_export::tesseract_lines(&devices::read_text(&j, &langs)?) } else { Vec::new() };
                    Ok((j, lines))
                })
                .await
                .unwrap_or_else(|_| Err(String::new()));
                match r.and_then(|(j, l)| if text { Ok(l) } else { pdf.add_jpeg_page_sized(&j, size, dpi, &l).map(|()| l) }) {
                    Ok(l) => all.push(l),
                    Err(e) => {
                        fault = Some(e);
                        break;
                    }
                }
            }
            s.work(-1);
            s.sync();
            let r = match (fault, path) {
                (Some(e), _) => Err(e),
                (None, Some(p)) => pdf.finish().and_then(|b| voffice_files::disk::write(&p, &b).map_err(|e| e.to_string())).map(|_| {
                    window::open_path(&s.app, &p);
                    // The pages are in a file now.
                    s.pages.borrow_mut().clear();
                    s.fill();
                    s.win.close();
                }),
                (None, None) if all.iter().all(Vec::is_empty) => Err(t("There are no words on these pages that Voffice can read.").into_owned()),
                (None, None) => scan_export::docx(&all).and_then(|b| voffice_files::open_bytes("text.docx", b, None).map_err(|e| e.to_string())).and_then(|(c, _)| {
                    let Content::Word(_) = &c else { return Err(String::new()) };
                    let ext = crate::settings::default_format(voffice_files::Family::Word).unwrap_or("docx");
                    window::show(&s.app, c, voffice_files::Origin::new_file(ext), &t("Text from paper")).map(|w| {
                        w.not_in_a_file();
                        w.win.present();
                    })
                }),
            };
            if let Err(e) = r {
                ui::tell(&s.win, &t("This did not work"), &e).await;
            }
            library::refresh();
        });
    }
}

/// The languages to read with: those of the person that Tesseract has here, and English.
fn languages(there: &[String]) -> Vec<String> {
    let long = |c: &str| match c.split(['_', '.', '@']).next().unwrap_or("") {
        "en" => "eng", "de" => "deu", "fr" => "fra", "es" => "spa", "pt" => "por", "hi" => "hin", "id" => "ind", "it" => "ita", "nl" => "nld", "pl" => "pol", "ru" => "rus", "uk" => "ukr", "tr" => "tur", "sv" => "swe",
        "mr" => "mar", "ta" => "tam", "te" => "tel", "bn" => "ben", "gu" => "guj", "kn" => "kan", "ml" => "mal", "pa" => "pan", "ur" => "urd", "ja" => "jpn", "ko" => "kor", "zh" => "chi_sim", "ar" => "ara",
        _ => "",
    };
    let mut out: Vec<String> = Vec::new();
    for l in glib::language_names().iter().map(|l| long(l)).chain(["eng"]) {
        if there.iter().any(|t| t == l) && !out.iter().any(|o| o == l) {
            out.push(l.to_string());
        }
    }
    if out.is_empty() { there.iter().take(1).cloned().collect() } else { out }
}

/// A picture as the core reads it, and its first settings.
fn read(i: image::RgbaImage, photo: bool) -> (Rgba, EditParams) {
    let (w, h) = (i.width() as usize, i.height() as usize);
    let data = i.into_raw();
    // A scanner gives the page alone, straight and clean.
    let e = if photo { scan_export::first_edit(&data, w, h) } else { EditParams { max_side: 7016, ..Default::default() } };
    (Rgba::from_vec(w, h, data), e)
}

fn brand_picture() -> gdk::Paintable {
    gtk::IconTheme::for_display(&gdk::Display::default().expect("a display")).lookup_icon("scanner-symbolic", &[], 128, 1, gtk::TextDirection::None, gtk::IconLookupFlags::empty()).upcast()
}
