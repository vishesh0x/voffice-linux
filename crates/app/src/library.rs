//! The start window: recent and starred files, and templates for new ones.

use crate::tf;
use crate::brand::{self, Kind};
use crate::i18n::t;
use crate::ui::{self, Later};
use crate::{editor, recover, window};
use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use voffice_files::recent::{Entry, Recent};
use voffice_files::Family;

struct Library {
    win: adw::ApplicationWindow,
    split: adw::NavigationSplitView,
    list: gtk::Box,
    search: gtk::SearchEntry,
    side: gtk::ListBox,
    busy: gtk::Revealer,
    busy_text: gtk::Label,
    left: gtk::Box,
    title: gtk::Box,
    later: Later,
}

thread_local! {
    static LIB: RefCell<Option<Rc<Library>>> = const { RefCell::new(None) };
    static THUMBS: RefCell<HashMap<PathBuf, gdk::Texture>> = RefCell::new(HashMap::new());
}

/// (id, family, name, words)
const TEMPLATES: [(&str, Family, &str, &str); 17] = [
    ("doc:blank", Family::Word, "Blank document", "An empty page"),
    ("sheet:blank", Family::Sheet, "Blank sheet", "Empty cells"),
    ("slides:blank", Family::Slides, "Blank slides", "One title slide"),
    ("doc:letter", Family::Word, "Letter", "Address, date and closing"),
    ("doc:resume", Family::Word, "Résumé", "Work, school and skills"),
    ("doc:meeting", Family::Word, "Meeting notes", "Agenda, notes, next steps"),
    ("doc:report", Family::Word, "Report", "Summary, parts and a table"),
    ("doc:proposal", Family::Word, "Project proposal", "Goal, plan and price"),
    ("sheet:budget", Family::Sheet, "Monthly budget", "Money in and money out"),
    ("sheet:invoice", Family::Sheet, "Invoice", "Lines, tax and total"),
    ("sheet:tasks", Family::Sheet, "Task tracker", "Who does what, by when"),
    ("sheet:grades", Family::Sheet, "Grade book", "Marks and averages"),
    ("sheet:expenses", Family::Sheet, "Expense report", "Receipts for a trip"),
    ("slides:pitch", Family::Slides, "Pitch deck", "An idea in a few slides"),
    ("slides:update", Family::Slides, "Project update", "Done, doing, next"),
    ("slides:lesson", Family::Slides, "Lesson", "Goals, steps, practice"),
    ("slides:event", Family::Slides, "Event", "When, where and what"),
];

fn with<T>(f: impl FnOnce(&Rc<Library>) -> T) -> Option<T> {
    let l = LIB.with(|l| l.borrow().clone());
    l.map(|l| f(&l))
}

pub fn show(app: &adw::Application) {
    if with(|l| l.win.present()).is_none() {
        let l = Library::new(app);
        LIB.with(|x| x.replace(Some(l.clone())));
        l.draw();
        l.win.present();
    }
}

/// The window for a question that belongs to no document.
pub fn parent(app: &adw::Application) -> gtk::Window {
    if let Some(w) = app.active_window() {
        return w;
    }
    show(app);
    app.active_window().or_else(|| with(|l| l.win.clone().upcast())).unwrap_or_default()
}

pub fn say(app: &adw::Application, text: &str) {
    let (p, t) = (parent(app), text.to_string());
    glib::spawn_future_local(async move { ui::tell(&p, "Voffice", &t).await });
}

pub fn busy(text: Option<&str>) {
    with(|l| {
        if let Some(t) = text {
            l.busy_text.set_label(t);
        }
        l.busy.set_reveal_child(text.is_some());
    });
}

/// A document opened: the start window makes room for it.
pub fn opened() {
    if let Some(l) = LIB.with(|l| l.borrow_mut().take()) {
        l.win.destroy();
    }
}

/// A document window closes. The last one leads back to the start window.
pub fn closed(win: &adw::ApplicationWindow) {
    let Some(app) = win.application().and_downcast::<adw::Application>() else { return };
    let w = win.clone();
    if app.windows().iter().all(|x| x == w.upcast_ref::<gtk::Window>()) && std::env::var_os("VOFFICE_TEST").is_none() {
        show(&app);
    }
}

pub fn leave_if_empty(_: &adw::Application) {}

pub fn refresh() {
    with(|l| {
        let me = Rc::downgrade(l);
        l.later.run(50, move || {
            if let Some(l) = me.upgrade() {
                l.draw();
            }
        });
    });
}

/// "/home/me/Documents/Work" as "~/Documents/Work".
pub fn short_folder(p: &Path) -> String {
    match p.strip_prefix(glib::home_dir()) {
        Ok(r) if r.as_os_str().is_empty() => t("Home").into_owned(),
        Ok(r) => format!("~/{}", r.display()),
        Err(_) => p.display().to_string(),
    }
}

fn day(ts: i64) -> (String, String) {
    let (Ok(d), Ok(n)) = (glib::DateTime::from_unix_local(ts), glib::DateTime::now_local()) else { return (t("Earlier").into_owned(), String::new()) };
    let f = |s: &str| d.format(s).map(|s| s.trim().to_string()).unwrap_or_default();
    let (a, b) = (d.year() * 400 + d.day_of_year(), n.year() * 400 + n.day_of_year());
    let short = if d.year() == n.year() { f("%-d %b") } else { f("%-d %b %Y") };
    let one = n.add_days(-1).is_ok_and(|y| y.year() == d.year() && y.day_of_year() == d.day_of_year());
    if a == b {
        (format!("{} · {}", t("TODAY"), short.to_uppercase()), f("%H:%M"))
    } else if one {
        (format!("{} · {}", t("YESTERDAY"), short.to_uppercase()), f("%H:%M"))
    } else if b - a < 7 {
        (t("THIS WEEK").into_owned(), short)
    } else {
        (t("EARLIER").into_owned(), short)
    }
}

impl Library {
    fn new(app: &adw::Application) -> Rc<Library> {
        let win = adw::ApplicationWindow::builder().application(app).title("Voffice").default_width(980).default_height(700).width_request(280).height_request(200).build();
        let side = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
        side.add_css_class("navigation-sidebar");
        ui::name(&side, &t("Sections"));
        for (icon, label) in [("document-open-recent-symbolic", "Recent"), ("starred-symbolic", "Starred"), ("document-new-symbolic", "New")] {
            let b = gtk::Box::builder().spacing(12).margin_top(8).margin_bottom(8).margin_start(4).build();
            b.append(&gtk::Image::from_icon_name(icon));
            b.append(&gtk::Label::new(Some(&t(label))));
            side.append(&b);
        }
        let sbar = adw::HeaderBar::builder().title_widget(&adw::WindowTitle::new("Voffice", "")).show_end_title_buttons(false).build();
        let foot = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(12).margin_bottom(20).valign(gtk::Align::End).vexpand(true).build();
        foot.append(&brand::mark(64));
        let line = gtk::Label::builder().label(&*t("Made for paper people")).justify(gtk::Justification::Center).build();
        line.add_css_class("words");
        foot.append(&line);
        let sbox = gtk::Box::new(gtk::Orientation::Vertical, 0);
        sbox.append(&side);
        sbox.append(&foot);
        let stv = adw::ToolbarView::builder().content(&sbox).build();
        stv.add_top_bar(&sbar);

        let search = gtk::SearchEntry::builder().placeholder_text(&*t("Find a file by name")).hexpand(true).width_chars(8).max_width_chars(36).build();
        ui::name(&search, &t("Find a file by name"));
        let bar = adw::HeaderBar::builder().title_widget(&adw::Clamp::builder().maximum_size(360).child(&search).build()).build();
        let open = gtk::Button::builder().label(&*t("Open…")).action_name("app.open").tooltip_text(&*t("Open a file (Ctrl+O)")).build();
        bar.pack_start(&open);
        let open_small = ui::icon_button("document-open-symbolic", "Open a file (Ctrl+O)", "app.open");
        open_small.set_visible(false);
        bar.pack_start(&open_small);
        let paper = gtk::Button::builder().label(&*t("Scan…")).action_name("app.scan").tooltip_text(&*t("Make a PDF from photos of paper, or with a scanner")).build();
        bar.pack_start(&paper);
        let menu = gtk::MenuButton::builder()
            .icon_name("open-menu-symbolic")
            .primary(true)
            .tooltip_text(&*t("Main menu (F10)"))
            .menu_model(&ui::menu(&[("Pages from paper…", "app.scan"), ("", ""), ("Settings", "app.settings"), ("Help", "app.help"), ("Keyboard shortcuts", "app.shortcuts"), ("About Voffice", "app.about"), ("", ""), ("Quit", "app.quit")]))
            .build();
        ui::name(&menu, &t("Main menu"));
        bar.pack_end(&menu);
        let title = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(24).margin_start(24).margin_end(24).build();
        let list = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_start(14).margin_end(14).margin_top(12).margin_bottom(24).vexpand(true).build();
        let left = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&title);
        col.append(&list);
        let scroll = gtk::ScrolledWindow::builder().child(&adw::Clamp::builder().maximum_size(900).tightening_threshold(700).child(&col).build()).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        scroll.add_css_class("paper");
        let busy_text = gtk::Label::new(None);
        busy_text.add_css_class("words");
        let b = gtk::Box::builder().spacing(10).halign(gtk::Align::Center).margin_top(8).margin_bottom(8).build();
        b.append(&gtk::Spinner::builder().spinning(true).build());
        b.append(&busy_text);
        let busy = gtk::Revealer::builder().child(&b).transition_type(gtk::RevealerTransitionType::SlideUp).build();
        let tv = adw::ToolbarView::builder().content(&scroll).build();
        tv.add_top_bar(&bar);
        tv.add_top_bar(&left);
        tv.add_bottom_bar(&busy);
        let split = adw::NavigationSplitView::builder().min_sidebar_width(180.0).max_sidebar_width(220.0).build();
        split.set_sidebar(Some(&adw::NavigationPage::new(&stv, "Voffice")));
        split.set_content(Some(&adw::NavigationPage::new(&tv, &t("Files"))));
        win.set_content(Some(&split));
        let bp = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 700.0, adw::LengthUnit::Sp));
        bp.add_setter(&split, "collapsed", Some(&true.to_value()));
        win.add_breakpoint(bp);
        // Half of a small screen in a tiling desktop: the main menu has “Pages from paper…”, and Open is an icon.
        let small = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 460.0, adw::LengthUnit::Sp));
        small.add_setter(&split, "collapsed", Some(&true.to_value()));
        small.add_setter(&paper, "visible", Some(&false.to_value()));
        small.add_setter(&open, "visible", Some(&false.to_value()));
        small.add_setter(&open_small, "visible", Some(&true.to_value()));
        win.add_breakpoint(small);
        split.set_show_content(true);

        let l = Rc::new(Library { win: win.clone(), split: split.clone(), list, search, side, busy, busy_text, left, title, later: Later::default() });
        window::drop_files(&win);
        win.connect_close_request(|_| {
            LIB.with(|l| l.borrow_mut().take());
            glib::Propagation::Proceed
        });
        l.side.select_row(l.side.row_at_index(0).as_ref());
        let me = Rc::downgrade(&l);
        l.side.connect_row_activated(move |_, _| {
            split.set_show_content(true);
            if let Some(l) = me.upgrade() {
                l.draw();
            }
        });
        let me = Rc::downgrade(&l);
        l.search.connect_search_changed(move |_| {
            if let Some(l) = me.upgrade() {
                l.draw();
            }
        });
        l.search.set_key_capture_widget(Some(&win));
        l.offer_left();
        l
    }

    fn section(&self) -> i32 {
        self.side.selected_row().map_or(0, |r| r.index())
    }

    /// Work that a crash left behind.
    fn offer_left(self: &Rc<Library>) {
        let left = recover::left();
        if left.is_empty() {
            return;
        }
        let text = if left.len() == 1 { tf!("Voffice closed before “{a}” was saved.", a = left[0].1) } else { tf!("Voffice closed before {a} files were saved.", a = left.len()) };
        // In a narrow window the buttons go under the words.
        let row = gtk::Box::builder().spacing(8).build();
        row.add_css_class("left-bar");
        let words = gtk::Label::builder().label(text).hexpand(true).xalign(0.0).wrap(true).width_chars(24).build();
        let (no, yes) = (gtk::Button::with_label(&t("Throw away")), gtk::Button::with_label(&t("Get it back")));
        yes.add_css_class("suggested-action");
        let both = gtk::Box::builder().spacing(8).halign(gtk::Align::End).valign(gtk::Align::Center).build();
        both.append(&no);
        both.append(&yes);
        row.append(&words);
        row.append(&both);
        self.split.bind_property("collapsed", &row, "orientation").transform_to(|_, narrow: bool| Some(if narrow { gtk::Orientation::Vertical } else { gtk::Orientation::Horizontal })).sync_create().build();
        self.left.append(&row);
        let (win, bar, files) = (self.win.clone(), row.clone(), left.clone());
        no.connect_clicked(move |_| {
            let (win, bar, files) = (win.clone(), bar.clone(), files.clone());
            glib::spawn_future_local(async move {
                let (cancel, throw) = (t("Cancel"), t("Throw away"));
                let a = [("cancel", &*cancel, adw::ResponseAppearance::Default), ("ok", &*throw, adw::ResponseAppearance::Destructive)];
                if ui::choose(&win, &t("Throw the unsaved work away?"), &t("You cannot get it back after this."), &a).await == "ok" {
                    files.iter().for_each(|f| recover::remove(&f.0));
                    bar.set_visible(false);
                }
            });
        });
        let app = self.win.application().and_downcast::<adw::Application>();
        yes.connect_clicked(move |_| {
            row.set_visible(false);
            if let Some(app) = &app {
                for (copy, name, place) in &left {
                    window::open_left(app, copy, name, place.as_deref());
                }
            }
        });
    }

    fn head(&self, text: &str) {
        let text = t(text);
        let text = &*text;
        let now = self.title.first_child().and_downcast::<gtk::Label>().map(|l| l.label());
        if now.as_deref() == Some(text) {
            return;
        }
        while let Some(c) = self.title.first_child() {
            self.title.remove(&c);
        }
        let l = gtk::Label::builder().label(text).xalign(0.0).accessible_role(gtk::AccessibleRole::Heading).build();
        l.add_css_class("heading1");
        let w = l.create_pango_layout(Some(text));
        w.set_font_description(Some(&pango::FontDescription::from_string("Paper Mono 600 19")));
        self.title.append(&l);
        self.title.append(&brand::red_line(text, (f64::from(w.pixel_size().0) * 0.78) as i32));
    }

    fn draw(self: &Rc<Library>) {
        while let Some(c) = self.list.first_child() {
            self.list.remove(&c);
        }
        let q = self.search.text();
        let q = q.trim();
        let section = if q.is_empty() { self.section() } else { 0 };
        if section == 2 {
            self.head("Something new");
            self.draw_templates(&TEMPLATES);
            return;
        }
        let r = Recent::load();
        let mut all: Vec<Entry> = r.entries.clone();
        if !q.is_empty() {
            self.head("Search");
            all.retain(|e| documents_core::platform_logic::name_matches(&file_name(&e.path), q));
        } else if section == 1 {
            self.head("Starred");
            all.retain(|e| e.starred);
        } else {
            self.head("Recent");
            // The quick start for a new file is over the list.
            self.draw_templates(&TEMPLATES[..3]);
        }
        if all.is_empty() {
            let (t, w) = match (q.is_empty(), section) {
                (false, _) => (format!("{} “{q}”.", t("Nothing matches")), t("Try fewer letters, or open the file with Ctrl+O.").into_owned()),
                (_, 1) => (t("Nothing starred yet.").into_owned(), t("Star a file and it waits for you here.").into_owned()),
                _ => (t("A clean desk.").into_owned(), t("Open a file, drop one here, or start something new. Voffice works offline, and your files stay where they are.").into_owned()),
            };
            let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).valign(gtk::Align::Center).halign(gtk::Align::Center).vexpand(true).margin_top(30).build();
            b.append(&brand::mark(110));
            let l = gtk::Label::new(Some(&t));
            l.add_css_class("heading2");
            b.append(&l);
            let l = gtk::Label::builder().label(&w).wrap(true).max_width_chars(46).justify(gtk::Justification::Center).build();
            l.add_css_class("words");
            b.append(&l);
            self.list.append(&b);
            return;
        }
        let mut group = String::new();
        let mut rows: Option<gtk::ListBox> = None;
        for e in all {
            let (g, when) = day(e.opened);
            if g != group {
                let l = gtk::Label::builder().label(&g).xalign(0.0).margin_top(14).margin_start(10).margin_bottom(2).accessible_role(gtk::AccessibleRole::Heading).build();
                l.add_css_class("label-caps");
                self.list.append(&l);
                let b = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
                b.add_css_class("file-list");
                ui::name(&b, &g);
                let app = self.win.application().and_downcast::<adw::Application>();
                b.connect_row_activated(move |_, r| {
                    if let (Some(app), Some(p)) = (&app, path_of(r)) {
                        if !crate::remote::open_again(app, &p) {
                            window::open_path(app, &p);
                        }
                    }
                });
                self.list.append(&b);
                rows = Some(b);
                group = g;
            }
            if let Some(b) = &rows {
                b.append(&self.row(&e, &when));
            }
        }
    }

    fn row(self: &Rc<Library>, e: &Entry, when: &str) -> gtk::ListBoxRow {
        let name = file_name(&e.path);
        let kind = Kind::of(&name);
        let b = gtk::Box::builder().spacing(14).build();
        b.add_css_class("file-row");
        let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).width_request(38).height_request(50).accessible_role(gtk::AccessibleRole::Presentation).build();
        pic.add_css_class("thumb");
        let there = e.path.exists();
        if there {
            thumb(&e.path, &pic);
        }
        let st = kind.sticker();
        st.set_halign(gtk::Align::End);
        st.set_valign(gtk::Align::End);
        let o = gtk::Overlay::builder().child(&pic).width_request(96).build();
        // All names start at one line, also next to a wide slide.
        pic.set_halign(gtk::Align::Center);
        pic.set_margin_bottom(5);
        st.set_margin_end(2);
        o.add_overlay(&st);
        b.append(&o);
        let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).valign(gtk::Align::Center).hexpand(true).spacing(2).build();
        let n = gtk::Label::builder().label(&name).xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).build();
        n.add_css_class("name");
        let folder = e.path.parent().map(short_folder).unwrap_or_default();
        let f = gtk::Label::builder().label(if there { folder.clone() } else { tf!("Not found in {folder}", folder = folder) }).xalign(0.0).ellipsize(pango::EllipsizeMode::Middle).build();
        f.add_css_class("words");
        f.add_css_class("caption");
        col.append(&n);
        col.append(&f);
        b.append(&col);
        let size = std::fs::metadata(&e.path).map(|m| glib::format_size(m.len()).to_string()).unwrap_or_default();
        for (t, w) in [(size.as_str(), 9), (when, 7)] {
            let l = gtk::Label::builder().label(t).xalign(1.0).width_chars(w).build();
            l.add_css_class("data");
            // In a narrow window the name needs the place.
            self.split.bind_property("collapsed", &l, "visible").invert_boolean().sync_create().build();
            b.append(&l);
        }
        let star = ui::icon_button(if e.starred { "starred-symbolic" } else { "non-starred-symbolic" }, if e.starred { "Remove star" } else { "Star" }, "");
        star.set_valign(gtk::Align::Center);
        let (p, on) = (e.path.clone(), !e.starred);
        star.connect_clicked(move |_| {
            Recent::load().star(&p, on);
            refresh();
        });
        b.append(&star);
        let g = gio::SimpleActionGroup::new();
        let p = e.path.clone();
        ui::action(&g, "forget", move || {
            Recent::load().remove(&p);
            refresh();
        });
        let (p, win) = (e.path.clone(), self.win.clone());
        ui::action(&g, "folder", move || {
            let (p, win) = (p.clone(), win.clone());
            glib::spawn_future_local(async move {
                let _ = gtk::FileLauncher::new(Some(&gio::File::for_path(p))).open_containing_folder_future(Some(&win)).await;
            });
        });
        let (p, win) = (e.path.clone(), self.win.clone());
        ui::action(&g, "trash", move || {
            let (p, win) = (p.clone(), win.clone());
            glib::spawn_future_local(async move {
                let a = [("cancel", "Cancel", adw::ResponseAppearance::Default), ("ok", "Move to Trash", adw::ResponseAppearance::Destructive)];
                if ui::choose(&win, &tf!("Move “{a}” to the Trash?", a = file_name(&p)), "You can get it back from the Trash.", &a).await != "ok" {
                    return;
                }
                match gio::File::for_path(&p).trash_future(glib::Priority::DEFAULT).await {
                    Ok(()) => {
                        Recent::load().remove(&p);
                        refresh();
                    }
                    Err(e) => ui::tell(&win, "The file is still there", e.message()).await,
                }
            });
        });
        ui::enable(&g, "trash", there);
        let m = ui::menu_button("view-more-symbolic", "More", &[("Show in folder", "row.folder"), ("Remove from recents", "row.forget"), ("", ""), ("Move to Trash…", "row.trash")]);
        m.set_valign(gtk::Align::Center);
        m.insert_action_group("row", Some(&g));
        b.append(&m);
        let r = gtk::ListBoxRow::builder().child(&b).tooltip_text(e.path.display().to_string()).build();
        r.update_property(&[gtk::accessible::Property::Label(&format!("{name}, {}, {folder}, {when}", kind.words()))]);
        // SAFETY: the value is only read as the same type, in `path_of`.
        unsafe { r.set_data("path", e.path.clone()) };
        r
    }

    fn draw_templates(&self, list: &[(&'static str, Family, &'static str, &'static str)]) {
        let f = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).column_spacing(12).row_spacing(14).max_children_per_line(4).min_children_per_line(1).homogeneous(true).margin_start(10).margin_end(10).margin_top(8).margin_bottom(4).build();
        let small = list.len() == 3;
        if small {
            f.set_max_children_per_line(3);
        }
        for (i, (id, family, name, words)) in list.iter().enumerate() {
            let col = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).build();
            let st = Kind::of_family(*family).sticker();
            st.set_halign(gtk::Align::Start);
            col.append(&st);
            if !small {
                // The top of the page looks out of the lower edge of a small desk.
                let pic = gtk::Picture::builder().content_fit(gtk::ContentFit::Cover).can_shrink(true).height_request(92).margin_top(12).margin_start(18).margin_end(18).valign(gtk::Align::End).accessible_role(gtk::AccessibleRole::Presentation).build();
                pic.add_css_class("tile-page");
                template_thumb(id, *family, &pic);
                let desk = gtk::Box::builder().orientation(gtk::Orientation::Vertical).margin_top(4).overflow(gtk::Overflow::Hidden).build();
                desk.add_css_class("tile-desk");
                desk.append(&pic);
                col.append(&desk);
            }
            let n = gtk::Label::builder().label(&*t(name)).xalign(0.0).margin_top(4).build();
            n.add_css_class("name");
            let w = gtk::Label::builder().label(&*t(words)).xalign(0.0).ellipsize(pango::EllipsizeMode::End).build();
            w.add_css_class("words");
            w.add_css_class("caption");
            col.append(&n);
            col.append(&w);
            let b = gtk::Button::builder().child(&col).build();
            b.set_detailed_action_name(&format!("app.new::{id}"));
            b.add_css_class("sheet-card");
            if i % 2 == 1 {
                b.add_css_class("even");
            }
            ui::name(&b, &format!("{}: {}. {}", t("New"), t(name), t(words)));
            let c = gtk::FlowBoxChild::builder().child(&b).focusable(false).build();
            f.append(&c);
        }
        self.list.append(&f);
    }
}

fn path_of(r: &gtk::ListBoxRow) -> Option<PathBuf> {
    // SAFETY: "path" is only set in `Library::row`, with this type.
    unsafe { r.data::<PathBuf>("path").map(|p| p.as_ref().clone()) }
}

fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// The first page of a file, made on another thread and kept in the cache folder.
fn thumb(path: &Path, pic: &gtk::Picture) {
    let Ok(m) = std::fs::metadata(path) else { return };
    let when = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let key = voffice_files::short_hash(format!("{}|{when}|{}|2", path.display(), m.len()).as_bytes());
    let cache = glib::user_cache_dir().join("voffice/thumbs").join(format!("{key}.png"));
    if let Some(t) = THUMBS.with(|t| t.borrow().get(&cache).cloned()) {
        pic.set_paintable(Some(&t));
        return;
    }
    // Very large files keep an empty page: the picture is not worth the wait.
    if m.len() > 40_000_000 {
        return;
    }
    let (path, pic) = (path.to_path_buf(), pic.downgrade());
    glib::spawn_future_local(async move {
        let c = cache.clone();
        let made = gio::spawn_blocking(move || {
            if let Ok(t) = gdk::Texture::from_filename(&c) {
                return Some(t);
            }
            let r = std::panic::catch_unwind(|| {
                // A file with a password shows an empty page.
                let (content, _) = voffice_files::open(&path, None).ok()?;
                editor::first_page(content, 152.0)
            });
            let t = editor::texture(r.ok().flatten()?);
            let _ = std::fs::create_dir_all(c.parent()?);
            let _ = t.save_to_png(&c);
            Some(t)
        })
        .await;
        if let (Ok(Some(t)), Some(p)) = (made, pic.upgrade()) {
            p.set_paintable(Some(&t));
            THUMBS.with(|m| m.borrow_mut().insert(cache, t));
        }
    });
}

/// The picture with the natural size of a small card. At its own size only one card fits beside another.
fn as_card(t: &gdk::Texture) -> Option<gdk::Paintable> {
    let (w, h) = (150.0, 150.0 * t.height() as f32 / t.width().max(1) as f32);
    let s = gtk::Snapshot::new();
    s.append_texture(t, &gtk::graphene::Rect::new(0.0, 0.0, w, h));
    s.to_paintable(Some(&gtk::graphene::Size::new(w, h)))
}

fn template_thumb(id: &'static str, family: Family, pic: &gtk::Picture) {
    let key = PathBuf::from(id);
    if let Some(t) = THUMBS.with(|t| t.borrow().get(&key).cloned()) {
        pic.set_paintable(as_card(&t).as_ref());
        return;
    }
    let pic = pic.downgrade();
    glib::spawn_future_local(async move {
        let name = id.split_once(':').map_or("blank", |x| x.1);
        let made = gio::spawn_blocking(move || -> Option<gdk::Texture> {
            let c = match family {
                Family::Sheet => voffice_files::Content::Sheet(voffice_files::workbook::Workbook::template(name)),
                Family::Slides => voffice_files::Content::Slides(voffice_files::deck::DeckFile::template(name).ok()?),
                _ => voffice_files::Content::Word(Box::new(voffice_files::word::template(name))),
            };
            let (mut d, w, h, stride) = editor::first_page(c, 480.0)?;
            let h = h.min(w * 9 / 16);
            d.truncate((h * stride) as usize);
            Some(editor::texture((d, w, h, stride)))
        })
        .await;
        if let (Ok(Some(t)), Some(p)) = (made, pic.upgrade()) {
            p.set_paintable(as_card(&t).as_ref());
            THUMBS.with(|m| m.borrow_mut().insert(key, t));
        }
    });
}
