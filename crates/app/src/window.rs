//! The window of an open document: tools, find bar, saving, printing.

use crate::i18n::t;
use crate::tf;
use crate::brand;
use crate::editor::{Ed, Folio, Host, Query};
use crate::strip::Zoom;
use crate::ui::{self, Later};
use crate::{library, print, recover, word};
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use voffice_files::{Content, Family, Origin, Problem};

pub struct DocWin {
    me: Weak<DocWin>,
    pub win: adw::ApplicationWindow,
    pub ed: Ed,
    pub family: Family,
    pub origin: RefCell<Origin>,
    /// The macros of the file.
    pub macros: RefCell<Option<Arc<documents_core::macros::Project>>>,
    /// The name of a file that was never saved.
    untitled: RefCell<String>,
    saved: Cell<u64>,
    /// Losses that the user already accepted for this file, so that each save does not ask again.
    accepted: RefCell<Vec<String>>,
    title: adw::WindowTitle,
    banners: gtk::Box,
    split: adw::OverlaySplitView,
    pub host: Rc<Host>,
    find: FindBar,
    place: gtk::MenuButton,
    message: gtk::Label,
    stamp_at: gtk::Box,
    count: gtk::Label,
    zoom: gtk::MenuButton,
    actions: gio::SimpleActionGroup,
    quiet: Later,
    unstamp: Later,
    autosave: Later,
    pub recovery: recover::Slot,
    shown: RefCell<Folio>,
}

struct FindBar {
    row: gtk::Box,
    root: gtk::Revealer,
    entry: gtk::SearchEntry,
    count: gtk::Label,
    case: gtk::ToggleButton,
    whole: gtk::ToggleButton,
    replace_row: gtk::Box,
    with: gtk::Entry,
}

thread_local! {
    static OPEN: RefCell<Vec<Weak<DocWin>>> = const { RefCell::new(Vec::new()) };
}

pub fn all() -> Vec<Rc<DocWin>> {
    OPEN.with(|o| {
        o.borrow_mut().retain(|w| w.strong_count() > 0);
        o.borrow().iter().filter_map(Weak::upgrade).collect()
    })
}

fn find_open(path: &Path) -> Option<Rc<DocWin>> {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    all().into_iter().find(|w| w.origin.borrow().path.as_ref().is_some_and(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == real))
}

/// Opens a file in a window of its own, or shows the window that has it.
pub fn open_path(app: &adw::Application, path: &Path) {
    if let Some(w) = find_open(path) {
        w.win.present();
        return;
    }
    let (app, path) = (app.clone(), path.to_path_buf());
    // The program stays alive while the file loads.
    let hold = app.hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
        open_file(&app, path).await;
    });
}

pub fn is_open(path: &Path) -> bool {
    find_open(path).is_some()
}

async fn open_file(app: &adw::Application, path: PathBuf) {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    library::busy(Some(&tf!("Opening {name}…", name = name)));
    let mut password: Option<String> = None;
    let r = loop {
        let (p, pw) = (path.clone(), password.clone());
        let r = gio::spawn_blocking(move || {
            // A file that makes the reader fail must not take the program down.
            std::panic::catch_unwind(|| voffice_files::open(&p, pw.as_deref())).unwrap_or_else(|_| Err(Problem::new("This file is damaged in a way that Voffice cannot read.")))
        })
        .await
        .unwrap_or_else(|_| Err(Problem::new("Voffice could not read this file.")));
        let wrong = matches!(r, Err(Problem::WrongPassword));
        if !wrong && !matches!(r, Err(Problem::PasswordNeeded)) {
            break r;
        }
        let parent = library::parent(app);
        match ask_password(&parent, &name, wrong).await {
            Some(p) => password = Some(p),
            None => {
                library::busy(None);
                library::leave_if_empty(app);
                return;
            }
        }
    };
    library::busy(None);
    match r {
        Ok((content, origin)) => {
            // Someone may have opened it twice while it loaded.
            if let Some(w) = find_open(&path) {
                w.win.present();
                return;
            }
            match show(app, content, origin, &name) {
                Ok(w) => {
                    voffice_files::recent::Recent::load().add(&path, voffice_files::recent::now());
                    crate::desktop::note_recent(&path);
                    if let Some(who) = crate::desktop::foreign_lock(&path) {
                        w.say(&crate::i18n::t("Another program has this file open: {who}. Saving here asks first if it changes.").replace("{who}", &who));
                    }
                    w.win.present();
                    library::opened();
                }
                Err(e) => ui::tell(&library::parent(app), &tf!("“{name}” did not open", name = name), &e).await,
            }
        }
        Err(e) => {
            let parent = library::parent(app);
            ui::tell(&parent, &tf!("“{name}” did not open", name = name), &e.to_string()).await;
            library::refresh();
        }
    }
}

async fn ask_password(parent: &gtk::Window, name: &str, wrong: bool) -> Option<String> {
    let d = adw::AlertDialog::builder()
        .heading(tf!("“{name}” has a password", name = name))
        .body(&*t(if wrong { "This password is not right. Try it again." } else { "Type the password of the file." }))
        .close_response("cancel")
        .default_response("ok")
        .build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("Open"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let e = gtk::PasswordEntry::builder().show_peek_icon(true).activates_default(true).build();
    ui::name(&e, "Password");
    ui::name(&e, "Password");
    d.set_extra_child(Some(&e));
    d.set_focus(Some(&e));
    let r = d.choose_future(Some(parent)).await;
    (r == "ok").then(|| e.text().to_string())
}

/// A new document from a template.
pub fn new_file(app: &adw::Application, family: Family, template: &str, name: &str) {
    let content = match family {
        Family::Word => Content::Word(Box::new(voffice_files::word::template(template))),
        Family::Sheet => Content::Sheet(voffice_files::workbook::Workbook::template(template)),
        Family::Slides => match voffice_files::deck::DeckFile::template(template) {
            Ok(d) => Content::Slides(d),
            Err(e) => return library::say(app, &e.to_string()),
        },
        Family::Pdf | Family::Picture => return,
    };
    let ext = crate::settings::default_format(family).unwrap_or(voffice_files::writable(family)[0].0);
    if let Ok(w) = show(app, content, Origin::new_file(ext), name) {
        w.win.present();
        library::opened();
    }
}

pub fn show(app: &adw::Application, content: Content, origin: Origin, name: &str) -> Result<Rc<DocWin>, String> {
    voffice_draw::fonts::add_embedded(content.fonts(), &glib::user_cache_dir().join("voffice/embedded"));
    let family = content.family();
    let host = Rc::new(Host::default());
    let ed: Ed = match content {
        Content::Word(d) => word::WordView::new(*d, host.clone()),
        Content::Sheet(w) => crate::sheet::SheetView::new(w, host.clone()),
        Content::Slides(d) => crate::deck::DeckView::new(d, host.clone()),
        Content::Pdf(b) => crate::pdf::PdfView::new(b, host.clone())?,
        Content::Picture(b) => crate::picture::view(b, host.clone()),
    };
    let w = DocWin::new(app, ed, family, origin, name, &host);
    OPEN.with(|o| o.borrow_mut().push(Rc::downgrade(&w)));
    Ok(w)
}

/// Opens a web or mail address with the program that the user has for it. Other kinds of address are not opened: a
/// document can hold any address, also one that starts a program.
pub fn open_link(win: Option<&adw::ApplicationWindow>, link: &str) {
    let link = link.trim();
    let safe = ["https://", "http://", "mailto:", "tel:"].iter().any(|s| link.to_lowercase().starts_with(s));
    let Some(win) = win.cloned() else { return };
    let link = link.to_string();
    glib::spawn_future_local(async move {
        if !safe {
            ui::tell(&win, "Voffice does not open this link", &tf!("The link goes to “{link}”. Only web and mail addresses open from a document.", link = link)).await;
        } else if gtk::UriLauncher::new(&link).launch_future(Some(&win)).await.is_err() {
            ui::tell(&win, "The link did not open", &link).await;
        }
    });
}

/// Formats that keep only a part of a document.
fn is_simple(ext: &str) -> bool {
    matches!(ext, "txt" | "md" | "csv" | "html" | "epub")
}

impl DocWin {
    fn new(app: &adw::Application, ed: Ed, family: Family, origin: Origin, name: &str, host: &Rc<Host>) -> Rc<DocWin> {
        let win = adw::ApplicationWindow::builder().application(app).default_width(1120).default_height(780).width_request(280).height_request(200).build();
        let title = adw::WindowTitle::new(name, "");
        let header = adw::HeaderBar::builder().title_widget(&title).build();
        // What goes away in a narrow window. Each has another place: the main menu, or the keys.
        let mut wide: Vec<gtk::Widget> = Vec::new();
        let home = ui::icon_button("go-home-symbolic", "Files", "app.library");
        header.pack_start(&home);
        wide.push(home.upcast());
        let side = ed.side();
        if side.is_some() {
            header.pack_start(&ui::toggle("sidebar-show-symbolic", "Sidebar (F9)", "win.sidebar"));
        }
        if family != Family::Picture {
            header.pack_start(&ui::icon_button("edit-undo-symbolic", "Undo (Ctrl+Z)", "win.undo"));
            let redo = ui::icon_button("edit-redo-symbolic", "Redo (Ctrl+Shift+Z)", "win.redo");
            header.pack_start(&redo);
            wide.push(redo.upcast());
        }
        let first = gio::Menu::new();
        first.append(Some(&t("New window")), Some("app.library"));
        first.append(Some(&t("Open…")), Some("app.open"));
        let file = ui::menu(&[
            ("Save", "win.save"),
            ("Save as…", "win.save-as"),
            ("Export as PDF…", "win.export-pdf"),
            ("Print…", "win.print"),
            ("Password…", "win.password"),
            ("Macros…", "win.macros"),
            ("", ""),
            ("Find", "win.find"),
            ("Replace", "win.replace"),
            ("Full screen", "win.fullscreen"),
            ("Show in folder", "win.folder"),
            ("", ""),
            ("Settings", "app.settings"),
            ("Help", "app.help"),
            ("Keyboard shortcuts", "app.shortcuts"),
            ("About Voffice", "app.about"),
        ]);
        file.prepend_section(None, &first);
        let menu = gtk::MenuButton::builder().icon_name("open-menu-symbolic").menu_model(&file).tooltip_text(&*t("Main menu (F10)")).primary(true).build();
        ui::name(&menu, "Main menu");
        header.pack_end(&menu);
        if family != Family::Picture {
            let save = gtk::Button::builder().label(&*t("Save")).tooltip_text(&*t("Save (Ctrl+S)")).action_name("win.save").build();
            header.pack_end(&save);
            // In a narrow window Save is in the main menu and on Ctrl+S.
            // Its label made the content need 434 px in a 430 px window.
            wide.push(save.upcast());
        }
        if family == Family::Slides {
            let ways = ui::menu(&[("From the first slide", "ed.present"), ("From this slide", "ed.present-here"), ("", ""), ("With notes, in two windows", "ed.present-notes")]);
            let p = adw::SplitButton::builder().tooltip_text(&*t("Start the slide show (F5)")).dropdown_tooltip(&*t("Ways to present")).action_name("ed.present").menu_model(&ways).build();
            let icon = gtk::Image::from_icon_name("media-playback-start-symbolic");
            let word = gtk::Label::new(Some(&t("Present")));
            let both = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            both.append(&icon);
            both.append(&word);
            p.set_child(Some(&both));
            ui::name(p.upcast_ref::<gtk::Widget>(), "Present");
            wide.push(word.upcast());
            header.pack_end(&p);
        }
        if family != Family::Picture {
            let find = ui::icon_button("edit-find-symbolic", "Find (Ctrl+F)", "win.find");
            header.pack_end(&find);
            wide.push(find.upcast());
        }

        let bars = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let tools = ed.tools();
        if let Some(t) = &tools {
            bars.append(t);
        }
        let find = FindBar::new(ed.can_replace());
        bars.append(&find.root);
        let banners = gtk::Box::new(gtk::Orientation::Vertical, 0);
        bars.append(&banners);

        let folio = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        folio.add_css_class("folio-bar");
        let place = gtk::MenuButton::builder().label("").always_show_arrow(false).tooltip_text(&*t("Go to a page")).direction(gtk::ArrowType::Up).build();
        ui::name(&place, "Place in the document. Go to another one.");
        place.add_css_class("flat");
        place.add_css_class("folio");
        let stamp_at = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        let message = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).xalign(0.0).hexpand(true).accessible_role(gtk::AccessibleRole::Status).build();
        message.add_css_class("words");
        let count = gtk::Label::builder().ellipsize(gtk::pango::EllipsizeMode::End).accessible_role(gtk::AccessibleRole::Status).build();
        count.add_css_class("folio");
        let zoom = gtk::MenuButton::builder()
            .label("100 %")
            .direction(gtk::ArrowType::Up)
            .tooltip_text(&*t("Zoom"))
            .menu_model(&ui::menu(&[
                ("Fit page", "win.zoom::page"),
                ("Fit width", "win.zoom::width"),
                ("", ""),
                ("50 %", "win.zoom::50"),
                ("75 %", "win.zoom::75"),
                ("100 %", "win.zoom::100"),
                ("125 %", "win.zoom::125"),
                ("150 %", "win.zoom::150"),
                ("200 %", "win.zoom::200"),
                ("400 %", "win.zoom::400"),
            ]))
            .build();
        ui::name(&zoom, "Zoom");
        zoom.add_css_class("flat");
        zoom.add_css_class("folio");
        folio.append(&place);
        folio.append(&stamp_at);
        folio.append(&message);
        folio.append(&count);
        let (less, more) = (ui::icon_button("zoom-out-symbolic", "Zoom out (Ctrl+-)", "win.zoom::out"), ui::icon_button("zoom-in-symbolic", "Zoom in (Ctrl++)", "win.zoom::in"));
        folio.append(&less);
        folio.append(&zoom);
        folio.append(&more);
        wide.extend([less.upcast(), more.upcast(), count.clone().upcast()]);

        let split = adw::OverlaySplitView::builder().content(&ed.view()).min_sidebar_width(200.0).max_sidebar_width(300.0).sidebar_width_fraction(0.22).pin_sidebar(true).show_sidebar(side.is_some() && ed.side_first()).build();
        if let Some(s) = &side {
            split.set_sidebar(Some(s));
        }
        let tv = adw::ToolbarView::builder().content(&split).build();
        tv.add_top_bar(&header);
        tv.add_top_bar(&bars);
        tv.add_bottom_bar(&folio);
        tv.set_top_bar_style(adw::ToolbarStyle::Raised);
        win.set_content(Some(&tv));
        // In a narrow window the side list lies over the document.
        // GTK uses the last one that fits, so each width comes again for a low window (a quarter of a small screen).
        for low in [false, true] {
            for most in [f64::MAX, 720.0, 600.0] {
                if !low && most == f64::MAX {
                    continue;
                }
                let sp = adw::LengthUnit::Sp;
                let width = adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, most.min(9999.0), sp);
                let height = adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxHeight, 460.0, sp);
                let b = adw::Breakpoint::new(if low { adw::BreakpointCondition::new_and(width, height) } else { width });
                if most <= 720.0 {
                    b.add_setter(&split, "collapsed", Some(&true.to_value()));
                    b.add_setter(&split, "show-sidebar", Some(&false.to_value()));
                }
                if most <= 600.0 {
                    for w in &wide {
                        b.add_setter(w, "visible", Some(&false.to_value()));
                    }
                    // The find bar has two lines.
                    b.add_setter(&find.row, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
                }
                if low {
                    for on in [true, false] {
                        let (tv, ed) = (tv.downgrade(), Rc::downgrade(&ed));
                        let f = move |_: &adw::Breakpoint| {
                            if let (Some(tv), Some(ed)) = (tv.upgrade(), ed.upgrade()) {
                                if on {
                                    tv.add_css_class("low");
                                } else {
                                    tv.remove_css_class("low");
                                }
                                ed.short(on);
                            }
                        };
                        if on {
                            b.connect_apply(f);
                        } else {
                            b.connect_unapply(f);
                        }
                    }
                }
                win.add_breakpoint(b);
            }
        }

        let saved = ed.revision();
        let w = Rc::new_cyclic(|me| DocWin {
            me: me.clone(),
            win: win.clone(),
            host: host.clone(),
            ed,
            family,
            origin: RefCell::new(origin),
            macros: Default::default(),
            untitled: RefCell::new(name.to_string()),
            saved: Cell::new(saved),
            accepted: Default::default(),
            title,
            banners,
            split,
            find,
            place,
            message,
            stamp_at,
            count,
            zoom,
            actions: gio::SimpleActionGroup::new(),
            quiet: Later::default(),
            unstamp: Later::default(),
            autosave: Later::default(),
            recovery: recover::Slot::new(),
            shown: Default::default(),
        });
        let (a, b, c, d) = (Rc::downgrade(&w), Rc::downgrade(&w), Rc::downgrade(&w), Rc::downgrade(&w));
        host.connect(
            &win,
            move || {
                if let Some(w) = a.upgrade() {
                    w.changed();
                }
            },
            move || {
                if let Some(w) = b.upgrade() {
                    w.show_folio();
                }
            },
            move |t| {
                if let Some(w) = c.upgrade() {
                    w.say(t);
                }
            },
            move |t| {
                if let Some(w) = d.upgrade() {
                    w.stamp(t);
                }
            },
        );
        let me = Rc::downgrade(&w);
        host.on_press(move |p| me.upgrade().is_some_and(|w| crate::macros::pressed(&w, p)));
        w.add_actions();
        w.connect(tools.as_ref());
        w.show_notes();
        w.refresh();
        w.show_folio();
        w.ed.focus();
        crate::macros::look(&w);
        w
    }

    pub fn name(&self) -> String {
        self.origin.borrow().file_name().unwrap_or_else(|| self.untitled.borrow().clone())
    }

    /// Pages can show the name of the file and its folder.
    fn name_pages(&self, p: &mut dyn voffice_draw::export::Pages) {
        let folder = self.origin.borrow().path.as_ref().and_then(|p| p.parent()).map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        p.named(&self.name(), &folder);
    }

    pub fn dirty(&self) -> bool {
        self.ed.revision() != self.saved.get()
    }

    /// Work that is in no file yet, such as letters from a mail merge: closing the window asks about it.
    pub fn not_in_a_file(&self) {
        self.saved.set(u64::MAX);
        self.changed();
    }

    /// The title, and what can be undone.
    pub fn refresh(&self) {
        let o = self.origin.borrow();
        let name = self.name();
        let dirty = self.dirty();
        self.title.set_title(&if dirty { format!("• {name}") } else { name.clone() });
        self.host.folder.replace(o.path.as_ref().filter(|p| crate::remote::shown_folder(p).is_none()).and_then(|p| p.parent()).map(Path::to_path_buf));
        let folder = o.path.as_ref().and_then(|p| crate::remote::shown_folder(p).or_else(|| p.parent().map(library::short_folder)));
        self.title.set_subtitle(&match (&folder, dirty) {
            (None, _) => t("Not saved yet").into_owned(),
            (Some(f), true) => tf!("{f} · edited", f = f),
            (Some(f), false) => f.clone(),
        });
        self.win.set_title(Some(&name));
        let (u, r) = self.ed.can();
        ui::enable(&self.actions, "undo", u);
        ui::enable(&self.actions, "redo", r);
        ui::enable(&self.actions, "folder", o.path.is_some());
        ui::enable(&self.actions, "macros", self.macros.borrow().is_some() || crate::macro_list::can_write(self));
    }

    fn changed(&self) {
        self.refresh();
        self.schedule_autosave();
        if self.dirty() {
            let me = self.me.clone();
            self.recovery.schedule(move || {
                if let Some(w) = me.upgrade() {
                    w.write_recovery();
                }
            });
        } else {
            self.recovery.clear();
        }
    }

    /// With the setting on, a named file saves itself some minutes after the first change that is not saved.
    /// `save` still asks about anything a save would leave out, so an
    /// automatic save never drops parts in silence.
    fn schedule_autosave(&self) {
        if !crate::settings::autosave() || !self.dirty() {
            self.autosave.stop();
            return;
        }
        let named = { let o = self.origin.borrow(); o.path.is_some() && !o.as_copy };
        if !named {
            return;
        }
        let me = self.me.clone();
        self.autosave.keep(crate::settings::autosave_minutes() * 60_000, move || {
            if let Some(w) = me.upgrade() {
                if w.dirty() && crate::settings::autosave() {
                    glib::spawn_future_local(async move { w.save().await; });
                }
            }
        });
    }

    fn write_recovery(&self) {
        if !self.dirty() {
            return;
        }
        let started = std::time::Instant::now();
        // New macros need a kind of file that can hold them.
        let ext = if self.origin.borrow().macros.is_some() { voffice_files::default_ext(self.family, &self.origin.borrow().format) } else { voffice_files::writable(self.family).first().map_or("", |e| e.0) };
        // A password also protects the copy.
        let mut origin = self.origin.borrow().clone();
        origin.original = Default::default();
        let mut made = None;
        self.ed.with_content(&mut |c| made = voffice_files::prepare(c, &origin, &format!("x.{ext}")).ok());
        if let Some(p) = made {
            self.recovery.write(&p.bytes, ext, &self.name(), origin.path.as_deref(), started);
        }
    }

    fn show_folio(&self) {
        let f = self.ed.folio();
        let (u, r) = self.ed.can();
        ui::enable(&self.actions, "undo", u);
        ui::enable(&self.actions, "redo", r);
        if *self.shown.borrow() == f {
            return;
        }
        self.place.set_label(&f.place);
        self.place.set_visible(!f.place.is_empty());
        self.count.set_label(&f.count);
        self.zoom.set_label(&format!("{:.0} %", f.zoom));
        self.shown.replace(f);
    }

    pub fn say(&self, text: &str) {
        let text = t(text);
        self.message.set_label(&text);
        self.message.set_tooltip_text(Some(&text));
        let m = self.message.downgrade();
        self.quiet.run(6000, move || {
            if let Some(m) = m.upgrade() {
                m.set_label("");
                m.set_tooltip_text(None);
            }
        });
    }

    fn stamp(&self, t: &str) {
        while let Some(c) = self.stamp_at.first_child() {
            self.stamp_at.remove(&c);
        }
        let l = brand::stamp(t);
        self.stamp_at.append(&l);
        let b = self.stamp_at.downgrade();
        self.unstamp.run(2400, move || {
            if let (Some(b), Some(l)) = (b.upgrade(), b.upgrade().and_then(|b| b.first_child())) {
                b.remove(&l);
            }
        });
    }

    pub fn show_notes(&self) {
        while let Some(c) = self.banners.first_child() {
            self.banners.remove(&c);
        }
        let mut notes = self.ed.notes();
        notes.extend(crate::macros::note(self));
        let o = self.origin.borrow();
        if o.damaged {
            notes.insert(0, (t("This file is damaged. Here is what Voffice could read. Save it under a new name to keep it.").into_owned(), Some((t("Save as…").into_owned(), "win.save-as".into()))));
        } else if o.as_copy && o.path.is_some() && o.macros.is_some() {
            notes.insert(0, (tf!("The macros need a file of the kind .{a}. A save makes a new file.", a = o.format), None));
        } else if o.as_copy && o.path.is_some() {
            notes.insert(0, (tf!("This is a copy: Voffice cannot write .{a} files. A save makes a new file.", a = documents_core::office_logic::format_ext(&self.name())), None));
        }
        for (text, button) in notes {
            let b = adw::Banner::builder().title(&text).revealed(true).build();
            if let Some((label, action)) = button {
                b.set_button_label(Some(&label));
                b.set_action_name(Some(&action));
            }
            self.banners.append(&b);
        }
    }

    // ---------------------------------------------------------------- commands

    fn on(&self, name: &str, f: impl Fn(&Rc<DocWin>) + 'static) {
        let me = self.me.clone();
        ui::action(&self.actions, name, move || {
            if let Some(w) = me.upgrade() {
                f(&w);
            }
        });
    }

    fn add_actions(&self) {
        let task = |f: fn(Rc<DocWin>) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()>>>| {
            move |w: &Rc<DocWin>| {
                glib::spawn_future_local(f(w.clone()));
            }
        };
        self.on("save", task(|w| Box::pin(async move {
            w.save().await;
        })));
        self.on("save-as", task(|w| Box::pin(async move {
            w.save_as().await;
        })));
        self.on("export-pdf", task(|w| Box::pin(async move { w.export_pdf().await })));
        self.on("password", task(|w| Box::pin(async move { w.password().await })));
        self.on("print", |w| match w.ed.pages() {
            Ok(mut p) => {
                w.name_pages(p.as_mut());
                print::run(&w.win, p, &w.name());
            }
            Err(e) => w.say(&e),
        });
        self.on("macros", |w| crate::macro_list::show(w, None));
        self.on("undo", |w| {
            w.ed.undo();
            w.refresh();
        });
        self.on("redo", |w| {
            w.ed.redo();
            w.refresh();
        });
        self.on("find", |w| w.open_find(false));
        self.on("replace", |w| w.open_find(true));
        self.on("find-next", |w| w.find_step(1));
        self.on("find-previous", |w| w.find_step(-1));
        self.on("find-close", |w| w.close_find());
        self.on("folder", |w| {
            let Some(p) = w.origin.borrow().path.clone() else { return };
            let win = w.win.clone();
            glib::spawn_future_local(async move {
                let _ = gtk::FileLauncher::new(Some(&gio::File::for_path(p))).open_containing_folder_future(Some(&win)).await;
            });
        });
        self.on("fullscreen", |w| w.win.set_fullscreened(!w.win.is_fullscreen()));
        self.on("close", |w| w.win.close());
        let me = self.me.clone();
        ui::action_with(&self.actions, "zoom", move |z| {
            let Some(w) = me.upgrade() else { return };
            w.ed.zoom(match z {
                "in" => Zoom::In,
                "out" => Zoom::Out,
                "width" => Zoom::Width,
                "page" => Zoom::Page,
                p => Zoom::Percent(p.parse().unwrap_or(100.0)),
            });
            w.show_folio();
        });
        let split = self.split.clone();
        let a = ui::switch(&self.actions, "sidebar", self.split.shows_sidebar(), move || split.set_show_sidebar(!split.shows_sidebar()));
        a.set_enabled(self.split.sidebar().is_some());
        self.split.connect_show_sidebar_notify(move |s| a.set_state(&s.shows_sidebar().to_variant()));
        self.win.insert_action_group("win", Some(&self.actions));
        self.win.insert_action_group("ed", Some(&self.ed.actions()));
    }

    fn connect(self: &Rc<DocWin>, tools: Option<&gtk::Widget>) {
        let undo = [("<Control>z", "win.undo"), ("<Control><Shift>z", "win.redo"), ("<Control>y", "win.redo")];
        ui::keys(&self.ed.view(), &undo);
        if let Some(t) = tools {
            ui::keys(t, &undo);
        }
        // The keys go back to the document after a menu or a dialog: without this, they go nowhere.
        let me = self.me.clone();
        self.win.connect_focus_widget_notify(move |w| {
            if gtk::prelude::GtkWindowExt::focus(w).is_none() {
                let me = me.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
                    if let Some(w) = me.upgrade() {
                        w.take_keys(None);
                    }
                });
            }
        });
        let me = self.me.clone();
        self.win.connect_visible_dialog_notify(move |w| {
            if w.visible_dialog().is_none() {
                let me = me.clone();
                glib::timeout_add_local_once(std::time::Duration::from_millis(80), move || {
                    if let Some(w) = me.upgrade() {
                        w.take_keys(None);
                    }
                });
            }
        });
        let mut todo: Vec<gtk::Widget> = self.win.first_child().into_iter().collect();
        while let Some(w) = todo.pop() {
            todo.extend(w.next_sibling());
            let Some(b) = w.downcast_ref::<gtk::MenuButton>() else {
                todo.extend(w.first_child());
                continue;
            };
            let me = self.me.clone();
            b.connect_active_notify(move |b| {
                // The tip of an open menu lies over its first item.
                b.set_has_tooltip(!b.is_active());
                if !b.is_active() {
                    let (me, b) = (me.clone(), b.clone());
                    glib::idle_add_local_once(move || {
                        if let Some(w) = me.upgrade() {
                            w.take_keys(Some(&b));
                        }
                    });
                }
            });
        }
        let me = self.me.clone();
        self.win.connect_close_request(move |_| {
            let Some(w) = me.upgrade() else { return glib::Propagation::Proceed };
            // A macro that works has the document: it stops first.
            if crate::macros::stop(&w) {
                return glib::Propagation::Stop;
            }
            w.ed.commit();
            if !w.dirty() {
                w.recovery.clear();
                library::closed(&w.win);
                return glib::Propagation::Proceed;
            }
            glib::spawn_future_local(async move {
                if w.may_close().await {
                    w.recovery.clear();
                        library::closed(&w.win);
                    w.win.destroy();
                }
            });
            glib::Propagation::Stop
        });
        // The window holds its document until it closes. `destroy` comes only when nobody holds the window any more, and the
        // document does.
        let keep = RefCell::new(Some(self.clone()));
        self.win.connect_unrealize(move |_| {
            if let Some(w) = keep.take() {
                crate::macros::closed(&w);
            }
        });
        let me = self.me.clone();
        adw::StyleManager::default().connect_dark_notify(move |_| {
            if let Some(w) = me.upgrade() {
                w.ed.restyle();
            }
        });
        // Find bar.
        let f = &self.find;
        let me = self.me.clone();
        let search = Rc::new(move || {
            if let Some(w) = me.upgrade() {
                w.find_step(0);
            }
        });
        let s = search.clone();
        f.entry.connect_search_changed(move |_| s());
        let s = search.clone();
        f.case.connect_toggled(move |_| s());
        f.whole.connect_toggled(move |_| search());
        let me = self.me.clone();
        f.entry.connect_activate(move |_| {
            if let Some(w) = me.upgrade() {
                w.find_step(1);
            }
        });
        let me = self.me.clone();
        f.entry.connect_stop_search(move |_| {
            if let Some(w) = me.upgrade() {
                w.close_find();
            }
        });
        let me = self.me.clone();
        f.with.connect_activate(move |e| {
            if let Some(w) = me.upgrade() {
                w.ed.replace(&w.query(), &e.text());
                w.find_step(0);
            }
        });
        self.on("replace-one", |w| {
            w.ed.replace(&w.query(), &w.find.with.text());
            w.find_step(0);
        });
        self.on("replace-all", |w| {
            let n = w.ed.replace_all(&w.query(), &w.find.with.text());
            w.say(&match n {
                0 => "Nothing to replace.".into(),
                1 => "1 replacement made.".into(),
                n => tf!("{n} replacements made.", n = n),
            });
            w.find_step(0);
        });
        // Go to a page.
        let e = gtk::Entry::builder().placeholder_text(&*t("Page")).width_chars(10).build();
        ui::name(&e, "Go to");
        let pop = gtk::Popover::builder().child(&e).build();
        self.place.set_popover(Some(&pop));
        ui::name(&self.place, "Place in the document. Go to another one.");
        let me = self.me.clone();
        e.connect_activate(move |e| {
            if let Some(w) = me.upgrade() {
                pop.popdown();
                w.ed.go(&e.text());
                e.set_text("");
                w.ed.focus();
            }
        });
        drop_files(&self.win);
    }

    // ---------------------------------------------------------------- find

    fn query(&self) -> Query {
        Query { text: self.find.entry.text().to_string(), case: self.find.case.is_active(), whole: self.find.whole.is_active() }
    }

    fn open_find(&self, replace: bool) {
        self.ed.commit();
        self.find.root.set_reveal_child(true);
        self.find.replace_row.set_visible(replace && self.ed.can_replace());
        self.find.entry.grab_focus();
        self.find.entry.select_region(0, -1);
        self.find_step(0);
    }

    fn close_find(&self) {
        self.find.root.set_reveal_child(false);
        self.ed.find(&Query::default(), 0);
        self.ed.focus();
    }

    fn find_step(&self, step: i32) {
        let q = self.query();
        let (k, n) = self.ed.find(&q, step);
        self.find.count.set_label(&match (q.text.is_empty(), n) {
            (true, _) => String::new(),
            (_, 0) => t("Nothing").into_owned(),
            _ => tf!("{k} of {n}", k = k, n = n),
        });
        if !q.text.is_empty() && n == 0 {
            self.find.entry.add_css_class("error");
        } else {
            self.find.entry.remove_css_class("error");
        }
    }

    // ---------------------------------------------------------------- saving

    pub async fn save(self: &Rc<DocWin>) -> bool {
        self.ed.commit();
        let (path, copy) = {
            let o = self.origin.borrow();
            (o.path.clone(), o.as_copy)
        };
        match path {
            Some(p) if !copy => self.save_to(p, false).await,
            _ => self.save_as().await,
        }
    }

    pub async fn save_as(self: &Rc<DocWin>) -> bool {
        self.ed.commit();
        let formats = voffice_files::writable(self.family);
        if formats.is_empty() {
            return false;
        }
        let first = if self.origin.borrow().path.is_none() && self.origin.borrow().macros.is_none() {
            crate::settings::default_format(self.family).unwrap_or_else(|| voffice_files::default_ext(self.family, &self.origin.borrow().format))
        } else {
            voffice_files::default_ext(self.family, &self.origin.borrow().format)
        };
        let name = self.name();
        let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| t("Untitled").into_owned());
        let list = gio::ListStore::new::<gtk::FileFilter>();
        let mut chosen = None;
        for (ext, label) in formats {
            let f = ui::filter(&format!("{label} (.{ext})"), &[ext]);
            if *ext == first {
                chosen = Some(f.clone());
            }
            list.append(&f);
        }
        let d = gtk::FileDialog::builder().title(&*t("Save as")).filters(&list).initial_name(format!("{stem}.{first}")).build();
        d.set_default_filter(chosen.as_ref());
        if let Some(p) = self.origin.borrow().path.as_ref().and_then(|p| p.parent()) {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let Ok(f) = d.save_future(Some(&self.win)).await else { return false };
        let Some(mut path) = f.path().or_else(|| crate::remote::new_copy(&f)) else {
            self.say("There is no room for the copy of this file.");
            return false;
        };
        // A name with no known ending gets the right one, and never goes over another file.
        let ext = documents_core::office_logic::format_ext(&path.to_string_lossy());
        if !formats.iter().any(|x| x.0 == ext) {
            let base = path.clone();
            path = PathBuf::from(format!("{}.{first}", base.display()));
            let mut n = 1;
            while path.exists() {
                n += 1;
                path = PathBuf::from(format!("{} ({n}).{first}", base.display()));
            }
        }
        self.save_to(path, true).await
    }

    /// Writes the file. `asked`: the user just gave this name.
    async fn save_to(self: &Rc<DocWin>, path: PathBuf, asked: bool) -> bool {
        use adw::ResponseAppearance as A;
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let ext = documents_core::office_logic::format_ext(&name);
        let origin = self.origin.borrow().clone();
        let new = origin.path.is_none();
        let same_format = ext == origin.format;
        // A simple copy of a rich document: the window stays with the document.
        let copy = is_simple(&ext) && !same_format && !new;
        if is_simple(&ext) && !same_format {
            let what = match ext.as_str() {
                "csv" => "A CSV file keeps the values of the current sheet only: no formats, formulas or other sheets.",
                "txt" => "A plain text file keeps the words only: no formats, pictures or tables.",
                "md" => "A Markdown file keeps headings, lists, links and simple formats only.",
                _ => "This format does not keep the pages and every format of the document.",
            };
            let more = if copy { "Voffice makes a copy, and this window stays with the document." } else { "" };
            if ui::choose(&self.win, "Save in a simpler format?", &format!("{}{}{}", t(what), if copy { " " } else { "" }, t(more)), &[("cancel", "Cancel", A::Default), ("ok", "Save", A::Suggested)]).await != "ok" {
                return false;
            }
        }
        if voffice_files::drops_password(&origin, &name) && ui::choose(&self.win, "Save without the password?", "This format cannot hold a password. Everyone who gets the new file can open it.", &[("cancel", "Cancel", A::Default), ("ok", "Save without password", A::Destructive)]).await != "ok" {
            return false;
        }
        let rev = self.ed.revision();
        let mut made = Err(Problem::new("Nothing to save."));
        self.ed.with_content(&mut |c| {
            made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| voffice_files::prepare(c, &origin, &name)))
                .unwrap_or_else(|_| Err(Problem::new("Voffice could not make the file. Your changes are still open and nothing was written.")));
        });
        let made = match made {
            Ok(m) => m,
            Err(e) => {
                ui::tell(&self.win, "The file was not saved", &e.to_string()).await;
                return false;
            }
        };
        let lines = voffice_files::loss_lines(&made.losses, 8);
        if !lines.is_empty() && *self.accepted.borrow() != lines {
            let list: String = lines.iter().map(|l| format!("\n•  {l}")).collect();
            let body = tf!("Voffice cannot keep these parts of the file:\n{list}\n\nSave a copy to keep the first file as it is.", list = list);
            match ui::choose(&self.win, "This save leaves something out", &body, &[("cancel", "Cancel", A::Default), ("over", "Save anyway", A::Destructive), ("copy", "Save a copy…", A::Suggested)]).await.as_str() {
                "over" => {
                    self.accepted.replace(lines);
                }
                "copy" => {
                    self.accepted.replace(lines);
                    return Box::pin(self.save_as()).await;
                }
                _ => return false,
            }
        }
        let over = origin.path.as_deref() == Some(path.as_path());
        if let (true, false, Some(s)) = (over, asked, &origin.stamp) {
            if voffice_files::disk::changed_since(&path, s) {
                let gone = !path.exists();
                let (t, b) = if gone {
                    ("The file is not there any more", "Someone moved or deleted it. Save it again in the same place, or under another name.")
                } else {
                    ("Another program changed this file", "If you save over it, the changes of the other program are lost.")
                };
                match ui::choose(&self.win, t, b, &[("cancel", "Cancel", A::Default), ("over", if gone { "Save here" } else { "Save over it" }, if gone { A::Default } else { A::Destructive }), ("copy", "Save a copy…", A::Suggested)]).await.as_str() {
                    "over" => {}
                    "copy" => return Box::pin(self.save_as()).await,
                    _ => return false,
                }
            }
        }
        let bytes = Arc::new(made.bytes);
        let (b, p) = (bytes.clone(), path.clone());
        let r = gio::spawn_blocking(move || voffice_files::disk::write(&p, &b)).await.unwrap_or_else(|_| Err(Problem::new("The file could not be written.")));
        match r {
            Err(e) => {
                ui::tell(&self.win, "The file was not saved", &tf!("{e}\n\nYour changes are still open in this window.", e = e)).await;
                false
            }
            Ok(stamp) => {
                if !self.send(&path).await {
                    if over {
                        self.origin.borrow_mut().stamp = Some(stamp);
                    }
                    return false;
                }
                voffice_files::recent::Recent::load().add(&path, voffice_files::recent::now());
                crate::desktop::note_recent(&path);
                library::refresh();
                if copy {
                    self.say(&tf!("Saved a copy: {name}", name = name));
                    return true;
                }
                {
                    let mut o = self.origin.borrow_mut();
                    o.path = Some(path);
                    o.format = ext.clone();
                    o.stamp = Some(stamp);
                    o.as_copy = false;
                    o.damaged = false;
                    o.macros = None;
                    if voffice_files::drops_password(&origin, &name) {
                        o.password = None;
                    }
                    o.original = made.plain.map(Arc::new).unwrap_or(bytes);
                }
                self.saved.set(rev);
                self.recovery.clear();
                self.refresh();
                self.show_notes();
                if new {
                    self.stamp("SAVED");
                }
                self.say(&tf!("Saved in {a}.", a = self.title.subtitle()));
                if self.dirty() {
                    // Something was typed while the file was written.
                    self.changed();
                }
                true
            }
        }
    }

    /// Sends a file of another computer to its place. The copy here has all of the work when that fails.
    async fn send(self: &Rc<DocWin>, path: &Path) -> bool {
        use crate::i18n::t;
        use crate::remote::{send, Sent};
        use adw::ResponseAppearance as A;
        let win: &gtk::Window = self.win.upcast_ref();
        let mut r = send(path, false, win).await;
        if let Sent::Changed = r {
            let (a, b, c, d) = (t("Another program changed this file"), t("If you save over it, the changes of the other program are lost."), t("Cancel"), t("Save over it"));
            if ui::choose(&self.win, &a, &b, &[("cancel", &c, A::Default), ("over", &d, A::Destructive)]).await != "over" {
                return false;
            }
            r = send(path, true, win).await;
        }
        let Sent::Failed(e) = r else { return true };
        ui::tell(&self.win, &t("The file did not get to its place"), &format!("{e}\n\n{}", t("Your changes are still open in this window. Save again later, or save a copy on this computer."))).await;
        false
    }

    /// Sets, changes or takes away the password of the file. It is in the file after the next save.
    async fn password(self: &Rc<DocWin>) {
        let had = self.origin.borrow().password.is_some();
        let d = adw::AlertDialog::builder().heading(&*t(if had { "Change the password" } else { "Set a password" })).body(&*t("Without the password, nobody can open the file. Voffice cannot find a lost password.")).close_response("cancel").default_response("ok").build();
        d.add_response("cancel", &t("Cancel"));
        if had {
            d.add_response("none", &t("Remove the password"));
            d.set_response_appearance("none", adw::ResponseAppearance::Destructive);
        }
        d.add_response("ok", &t(if had { "Change" } else { "Set" }));
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        d.set_response_enabled("ok", false);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        let row = |name: &str| adw::PasswordEntryRow::builder().title(&*t(name)).activates_default(true).build();
        let (a, b) = (row("New password"), row("The same password again"));
        list.append(&a);
        list.append(&b);
        for r in [&a, &b] {
            let (d, a, b) = (d.downgrade(), a.downgrade(), b.downgrade());
            r.connect_changed(move |_| {
                if let (Some(d), Some(a), Some(b)) = (d.upgrade(), a.upgrade(), b.upgrade()) {
                    let same = a.text() == b.text();
                    d.set_response_enabled("ok", same && !a.text().is_empty());
                    if same || b.text().is_empty() { b.remove_css_class("error") } else { b.add_css_class("error") }
                }
            });
        }
        d.set_extra_child(Some(&list));
        d.set_focus(Some(&a));
        let new = match d.choose_future(Some(&self.win)).await.as_str() {
            "ok" => Some(a.text().to_string()),
            "none" => None,
            _ => return,
        };
        let ext = self.origin.borrow().format.clone();
        let holds = matches!(ext.as_str(), "docx" | "docm" | "xlsx" | "xlsm" | "pptx" | "pptm" | "odt" | "ods" | "odp" | "pdf");
        self.say(match (&new, holds) {
            (None, _) => "The password is gone after the next save.",
            (_, true) => "Save the file to put the password on it.",
            (_, false) => "This format cannot hold a password. Save the file as .docx, .xlsx or .pptx to put the password on it.",
        });
        self.origin.borrow_mut().password = new;
        self.saved.set(u64::MAX);
        self.changed();
    }

    /// Gives the keys to the document when no part of the window has them, or when `from` has them.
    fn take_keys(&self, from: Option<&gtk::MenuButton>) {
        let free = match gtk::prelude::GtkWindowExt::focus(&self.win) {
            None => true,
            // The item of a menu that opened a dialog.
            Some(f) if !f.is_mapped() => true,
            Some(f) => from.is_some_and(|b| f == *b.upcast_ref::<gtk::Widget>() || f.is_ancestor(b)),
        };
        if free && self.win.visible_dialog().is_none() {
            self.ed.focus();
        }
    }

    async fn may_close(self: &Rc<DocWin>) -> bool {
        use adw::ResponseAppearance as A;
        self.win.present();
        let body = if self.origin.borrow().path.is_some() { "The changes since the last save are lost if you do not save them." } else { "This document is lost if you do not save it." };
        match ui::choose(&self.win, &tf!("Save “{a}”?", a = self.name()), body, &[("cancel", "Cancel", A::Default), ("no", "Do not save", A::Destructive), ("save", "Save", A::Suggested)]).await.as_str() {
            "no" => true,
            "save" => self.save().await && !self.dirty(),
            _ => false,
        }
    }

    async fn export_pdf(self: &Rc<DocWin>) {
        self.ed.commit();
        let name = self.name();
        let stem = Path::new(&name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let d = gtk::FileDialog::builder().title(&*t("Export as PDF")).filters(&ui::filters(&[("PDF document", &["pdf"])])).initial_name(format!("{stem}.pdf")).build();
        if let Some(p) = self.origin.borrow().path.as_ref().and_then(|p| p.parent()) {
            d.set_initial_folder(Some(&gio::File::for_path(p)));
        }
        let Ok(f) = d.save_future(Some(&self.win)).await else { return };
        let Some(mut path) = f.path() else { return };
        if documents_core::office_logic::format_ext(&path.to_string_lossy()) != "pdf" {
            path = PathBuf::from(format!("{}.pdf", path.display()));
        }
        if find_open(&path).is_some() {
            ui::tell(&self.win, "The PDF was not made", "This PDF is open in Voffice. Close it, or use another name.").await;
            return;
        }
        let made = match self.ed.own_pdf() {
            Some(b) => Ok(b),
            None => self.ed.pages().and_then(|mut p| {
                self.name_pages(p.as_mut());
                voffice_draw::export::pdf(p.as_mut(), &stem)
            }),
        };
        let r = made.and_then(|b| voffice_files::disk::write(&path, &b).map_err(|e| e.to_string()));
        match r {
            Ok(_) => {
                self.stamp("EXPORTED");
                self.say(&tf!("{a} is ready.", a = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
                voffice_files::recent::Recent::load().add(&path, voffice_files::recent::now());
                crate::desktop::note_recent(&path);
                library::refresh();
            }
            Err(e) => ui::tell(&self.win, "The PDF was not made", &e).await,
        }
    }
}

impl FindBar {
    fn new(replace: bool) -> FindBar {
        let entry = gtk::SearchEntry::builder().placeholder_text(&*t("Find")).width_chars(6).max_width_chars(26).build();
        ui::name(&entry, "Find");
        let count = gtk::Label::builder().width_chars(10).xalign(0.0).accessible_role(gtk::AccessibleRole::Status).build();
        count.add_css_class("data");
        let sign = |label: &str, tip: &str| {
            let b = gtk::ToggleButton::builder().label(label).tooltip_text(&*t(tip)).focus_on_click(false).build();
            b.add_css_class("flat");
            ui::name(&b, tip);
            b
        };
        let (case, whole) = (sign("Aa", "Match capital letters"), sign("“ab”", "Whole words only"));
        let row = gtk::Box::builder().spacing(4).halign(gtk::Align::Center).build();
        let (what, how) = (gtk::Box::builder().spacing(4).build(), gtk::Box::builder().spacing(4).build());
        row.append(&what);
        row.append(&how);
        what.append(&entry);
        what.append(&ui::icon_button("go-up-symbolic", "Previous match (Shift+F3)", "win.find-previous"));
        what.append(&ui::icon_button("go-down-symbolic", "Next match (F3)", "win.find-next"));
        how.append(&case);
        how.append(&whole);
        how.append(&count);
        if replace {
            how.append(&ui::icon_button("edit-find-replace-symbolic", "Replace (Ctrl+H)", "win.replace"));
        }
        how.append(&ui::icon_button("window-close-symbolic", "Close (Esc)", "win.find-close"));
        let with = gtk::Entry::builder().placeholder_text(&*t("Replace with")).width_chars(6).max_width_chars(26).build();
        ui::name(&with, "Replace with");
        let replace_row = gtk::Box::builder().spacing(4).halign(gtk::Align::Center).visible(false).build();
        replace_row.append(&with);
        replace_row.append(&ui::text_button("Replace", "Replace this match", "win.replace-one"));
        replace_row.append(&ui::text_button("Replace all", "Replace every match", "win.replace-all"));
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_top(4).margin_bottom(6).build();
        col.append(&row);
        col.append(&replace_row);
        let root = gtk::Revealer::builder().child(&col).build();
        let c = gtk::ShortcutController::new();
        c.add_shortcut(gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string("Escape"), Some(gtk::NamedAction::new("win.find-close"))));
        root.add_controller(c);
        ui::keys(&root, &[("<Shift>F3", "win.find-previous"), ("<Control>g", "win.find-next"), ("<Control><Shift>g", "win.find-previous"), ("<Control>h", "win.replace")]);
        FindBar { root, row, entry, count, case, whole, replace_row, with }
    }
}

/// Files dropped on a window open.
pub fn drop_files(w: &adw::ApplicationWindow) {
    let t = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);
    let win = w.downgrade();
    t.connect_enter(move |_, _, _| {
        if let Some(w) = win.upgrade() {
            w.add_css_class("drop-here");
        }
        gdk::DragAction::COPY
    });
    let win = w.downgrade();
    t.connect_leave(move |_| {
        if let Some(w) = win.upgrade() {
            w.remove_css_class("drop-here");
        }
    });
    let win = w.downgrade();
    t.connect_drop(move |_, v, _, _| {
        let Some(w) = win.upgrade() else { return false };
        w.remove_css_class("drop-here");
        let Some(app) = w.application().and_downcast::<adw::Application>() else { return false };
        let Ok(l) = v.get::<gdk::FileList>() else { return false };
        for f in l.files().iter().take(20) {
            crate::remote::open(&app, f);
        }
        true
    });
    w.add_controller(t);
}

/// Commands of the whole program, and the keys for the commands of every window.
pub fn app_actions(app: &adw::Application) {
    let on = |name: &str, f: fn(&adw::Application)| {
        let a = app.downgrade();
        ui::action(app, name, move || {
            if let Some(a) = a.upgrade() {
                f(&a);
            }
        });
    };
    on("library", library::show);
    on("open", |app| {
        let app = app.clone();
        glib::spawn_future_local(async move {
            let d = gtk::FileDialog::builder().title(&*t("Open")).filters(&ui::filters(&open_filters())).build();
            let win = app.active_window();
            if let Ok(l) = d.open_multiple_future(win.as_ref()).await {
                for f in l.iter::<gio::File>().flatten() {
                    crate::remote::open(&app, &f);
                }
            }
        });
    });
    on("about", |app| {
        let d = adw::AboutDialog::builder()
            .application_name("Voffice")
            .application_icon(crate::APP_ID)
            .developer_name("Vishesh Raghuvanshi")
            .version(env!("CARGO_PKG_VERSION"))
            .comments(&*t("Made for paper people. No account, no cloud, no ads."))
            .license_type(gtk::License::Apache20)
            .build();
        d.add_legal_section("Paper Mono", Some("© The Paper Mono Project Authors"), gtk::License::Custom, Some("SIL Open Font License 1.1"));
        d.add_legal_section("Atkinson Hyperlegible Next", Some("© Braille Institute of America, Inc."), gtk::License::Custom, Some("SIL Open Font License 1.1"));
        d.present(app.active_window().as_ref());
    });
    on("settings", crate::settings::show);
    on("help", crate::help::show);
    on("scan", crate::scan::show);
    on("shortcuts", crate::settings::shortcuts);
    on("quit", |app| {
        // Every window asks about its own changes.
        for w in app.windows() {
            w.close();
        }
    });
    let a = app.downgrade();
    ui::action_with(app, "new", move |x| {
        let Some(app) = a.upgrade() else { return };
        let (kind, id) = x.split_once(':').unwrap_or((x, "blank"));
        let (family, name) = match kind {
            "sheet" => (Family::Sheet, "Untitled sheet"),
            "slides" => (Family::Slides, "Untitled slides"),
            _ => (Family::Word, "Untitled document"),
        };
        new_file(&app, family, id, &t(name));
    });
    // These win over the keys of a view, so a key that means something else in one view belongs to the lists of the views.
    for (action, keys) in [
        ("app.library", &["<Control><Shift>n"][..]),
        ("app.new::doc", &["<Control>n"]),
        ("app.open", &["<Control>o"]),
        ("app.quit", &["<Control>q"]),
        ("app.shortcuts", &["<Control>question"]),
        ("app.help", &["F1"]),
        ("app.settings", &["<Control>comma"]),
        ("win.save", &["<Control>s"]),
        ("win.save-as", &["<Control><Shift>s"]),
        ("win.print", &["<Control>p"]),
        ("win.find", &["<Control>f"]),
        ("win.find-next", &["F3"]),
        ("win.close", &["<Control>w"]),
        ("win.sidebar", &["F9"]),
        ("win.fullscreen", &["F11"]),
        ("win.zoom::in", &["<Control>plus", "<Control>equal", "<Control>KP_Add"]),
        ("win.zoom::out", &["<Control>minus", "<Control>KP_Subtract"]),
        ("win.zoom::100", &["<Control>0", "<Control>KP_0"]),
        ("ed.present", &["F5"]),
        ("ed.present-here", &["<Shift>F5"]),
    ] {
        app.set_accels_for_action(action, keys);
    }
}

fn open_filters() -> Vec<(&'static str, &'static [&'static str])> {
    vec![
        ("All files that Voffice opens", voffice_files::READABLE),
        ("Documents", &["docx", "doc", "odt", "rtf", "txt", "md", "html", "epub", "docm", "dotx", "fodt"]),
        ("Sheets", &["xlsx", "xls", "ods", "csv", "tsv", "xlsm", "xltx", "fods"]),
        ("Slides", &["pptx", "ppt", "odp", "pptm", "potx", "ppsx", "fodp"]),
        ("PDF documents", &["pdf"]),
        ("Pictures", ui::PICTURES),
    ]
}

/// Unsaved work from before a crash, as an open document with changes.
pub fn open_left(app: &adw::Application, copy: &Path, name: &str, place: Option<&Path>) {
    let (app, copy, name, place) = (app.clone(), copy.to_path_buf(), name.to_string(), place.map(Path::to_path_buf));
    let hold = app.hold();
    glib::spawn_future_local(async move {
        let _hold = hold;
        let mut pw: Option<String> = None;
        let (content, copy_origin) = loop {
            match voffice_files::open(&copy, pw.as_deref()) {
                Ok(x) => break x,
                Err(e @ (Problem::PasswordNeeded | Problem::WrongPassword)) => match ask_password(&library::parent(&app), &name, matches!(e, Problem::WrongPassword)).await {
                    Some(p) => pw = Some(p),
                    None => return,
                },
                Err(e) => return library::say(&app, &e.to_string()),
            }
        };
        let mut origin = Origin { path: None, stamp: None, ..copy_origin };
        if let Some(p) = place {
            let ext = documents_core::office_logic::format_ext(&p.to_string_lossy());
            if voffice_files::writable(content.family()).iter().any(|w| w.0 == ext) {
                // The file on the disk is the one to compare with, as if it had just been opened.
                if let Ok((_, o)) = voffice_files::open(&p, origin.password.as_deref()) {
                    origin = o;
                }
            }
        }
        let w = match show(&app, content, origin, &name) {
            Ok(w) => w,
            Err(e) => return library::say(&app, &e),
        };
        w.saved.set(u64::MAX);
        w.changed();
        w.write_recovery();
        recover::remove(&copy);
        w.win.present();
        w.say("Here is your unsaved work. Save it to keep it.");
        library::opened();
    });
}
