//! The window with the macros of a file: the list, and their text to read and to change. What a change means for the file is
//! in voffice-core.

use crate::macros::{changed, run_macro};
use crate::ui;
use crate::window::DocWin;
use adw::prelude::*;
use documents_core::macros::edit::{shown, shown_line};
use documents_core::macros::{self, Macro, ModuleKind, Project};
use gtk::{glib, pango};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

fn t(text: &str) -> String {
    crate::i18n::t(text).into_owned()
}

/// Whether a person can write macros for this document.
pub fn can_write(w: &DocWin) -> bool {
    matches!(w.family, voffice_files::Family::Word | voffice_files::Family::Sheet) && macros::store::empty(&w.origin.borrow().format).is_some()
}

/// What a row of the list stands for: a module, or a macro in it.
#[derive(Clone, PartialEq)]
struct Row {
    /// The library and the name of the module.
    module: (String, String),
    makro: Option<Macro>,
}

fn rows(p: &Project) -> Vec<Row> {
    let all = macros::list(p);
    let mut out = Vec::new();
    for m in &p.modules {
        let module = (m.library.clone(), m.name.clone());
        out.push(Row { module: module.clone(), makro: None });
        out.extend(all.iter().filter(|x| x.module == m.name && x.library == m.library).map(|x| Row { module: module.clone(), makro: Some(x.clone()) }));
    }
    out
}

/// The line where a macro starts, from 0.
fn line_of(text: &str, name: &str) -> usize {
    let is = |l: &str| {
        let l = l.to_lowercase();
        let mut words = l.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).skip_while(|w| *w != "sub");
        words.next().is_some() && words.next() == Some(&name.to_lowercase())
    };
    text.lines().position(is).unwrap_or(0)
}

/// Selects a line and brings it to the eye.
fn mark(v: &gtk::TextView, line: usize) {
    let b = v.buffer();
    let Some(from) = b.iter_at_line(line as i32) else { return };
    let mut to = from;
    to.forward_to_line_end();
    b.select_range(&from, &to);
    let v = v.clone();
    glib::idle_add_local_once(move || {
        let mut i = v.buffer().iter_at_mark(&v.buffer().get_insert());
        v.scroll_to_iter(&mut i, 0.1, false, 0.0, 0.0);
    });
}

struct Window {
    doc: std::rc::Weak<DocWin>,
    /// The macros with what the person changed.
    project: RefCell<Project>,
    changed: Cell<bool>,
    rows: RefCell<Vec<Row>>,
    /// The module whose text shows.
    now: RefCell<Option<(String, String)>>,
    /// The list or the text gets something new: that is no act of the person.
    quiet: Cell<bool>,
    list: gtk::ListBox,
    text: gtk::TextView,
    dialog: adw::Dialog,
    run: gtk::Button,
    rename: gtk::Button,
    delete: gtk::Button,
    warning: adw::Banner,
    body: gtk::Stack,
}

/// The window with the macros of a file. `at`: a module and a line of it that the person must see first.
pub fn show(w: &Rc<DocWin>, at: Option<(String, u32)>) {
    let p = w.macros.borrow().as_ref().map(|p| (**p).clone()).or_else(|| if can_write(w) { macros::store::empty(&w.origin.borrow().format) } else { None });
    let Some(p) = p else {
        w.say(&t("This file has no macros."));
        return;
    };
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
    list.add_css_class("navigation-sidebar");
    ui::name(&list, "Macros");
    // The list opens a row with one click: a macro starts with two, or with Enter.
    list.set_activate_on_single_click(false);
    let text = gtk::TextView::builder().monospace(true).editable(p.can_change()).accepts_tab(true).cursor_visible(true).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).build();
    text.buffer().set_enable_undo(true);
    ui::name(&text, "Text of the macro");
    let left = gtk::ScrolledWindow::builder().child(&list).hscrollbar_policy(gtk::PolicyType::Never).width_request(240).min_content_height(130).build();
    let right = gtk::ScrolledWindow::builder().child(&text).hexpand(true).vexpand(true).build();
    let both = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let line = gtk::Separator::new(gtk::Orientation::Vertical);
    both.append(&left);
    both.append(&line);
    both.append(&right);
    let first = gtk::Button::builder().label(t("Write a macro")).halign(gtk::Align::Center).build();
    first.add_css_class("pill");
    first.add_css_class("suggested-action");
    let none = adw::StatusPage::builder().title(t("This file has no macros")).description(t("A macro is a small program that does the same steps for you each time.")).child(&first).build();
    let body = gtk::Stack::new();
    body.add_named(&both, Some("list"));
    body.add_named(&none, Some("none"));

    let run = gtk::Button::builder().label(t("Run")).tooltip_text(t("Run the selected macro")).build();
    run.add_css_class("suggested-action");
    let tool = |icon: &str, tip: &str| {
        let b = gtk::Button::builder().icon_name(icon).tooltip_text(t(tip)).build();
        ui::name(&b, tip);
        b
    };
    let (add, rename, delete) = (tool("list-add-symbolic", "New module"), tool("document-edit-symbolic", "Rename the module"), tool("user-trash-symbolic", "Delete the module"));
    let title = adw::WindowTitle::new(&t("Macros"), &w.name());
    let head = adw::HeaderBar::builder().title_widget(&title).build();
    head.pack_start(&run);
    if p.can_change() {
        head.pack_start(&add);
        head.pack_end(&delete);
        head.pack_end(&rename);
    }
    let view = adw::ToolbarView::builder().content(&body).build();
    view.add_top_bar(&head);
    let mut notes = Vec::new();
    if p.damaged {
        notes.push(t("Some of the macros are damaged. Voffice could not read them."));
    }
    if !p.others.is_empty() {
        notes.push(t("This file also has scripts in other languages. Voffice does not run them."));
    }
    for n in notes {
        view.add_top_bar(&adw::Banner::builder().title(n).revealed(true).build());
    }
    let warning = adw::Banner::new("");
    view.add_top_bar(&warning);
    let dialog = adw::Dialog::builder().title(t("Macros")).content_width(880).content_height(560).width_request(340).height_request(280).child(&view).build();
    let b = adw::Breakpoint::new(adw::BreakpointCondition::new_length(adw::BreakpointConditionLengthType::MaxWidth, 560.0, adw::LengthUnit::Sp));
    b.add_setter(&both, "orientation", Some(&gtk::Orientation::Vertical.to_value()));
    b.add_setter(&line, "orientation", Some(&gtk::Orientation::Horizontal.to_value()));
    dialog.add_breakpoint(b);

    let me = Rc::new(Window {
        doc: Rc::downgrade(w),
        project: RefCell::new(p),
        changed: Cell::new(false),
        rows: RefCell::default(),
        now: RefCell::default(),
        quiet: Cell::new(false),
        list,
        text,
        dialog,
        run,
        rename,
        delete,
        warning,
        body,
    });
    me.connect(&add, &first);
    me.fill();
    let start = {
        let (p, rows) = (me.project.borrow(), me.rows.borrow());
        let line = |a: &(String, u32)| p.modules.iter().find(|m| m.name.eq_ignore_ascii_case(&a.0)).map(|m| (m, shown_line(&p, m, a.1.max(1)) as usize - 1));
        // The macro that holds the line, or its module.
        let of = |a: &(String, u32)| {
            let (m, n) = line(a)?;
            let text = shown(&p, m);
            rows.iter().rposition(|r| r.module.1 == m.name && r.module.0 == m.library && r.makro.as_ref().is_none_or(|x| line_of(&text, &x.name) <= n))
        };
        let row = at.as_ref().and_then(of).or_else(|| rows.iter().position(|r| r.makro.is_some())).unwrap_or(0);
        (row, at.as_ref().and_then(line).map(|x| x.1).filter(|_| !p.locked))
    };
    me.list.select_row(me.list.row_at_index(start.0 as i32).as_ref());
    if let Some(n) = start.1 {
        let tx = me.text.clone();
        glib::idle_add_local_once(move || mark(&tx, n));
    }
    me.dialog.present(Some(&w.win));
    me.list.grab_focus();
}

impl Window {
    fn connect(self: &Rc<Self>, add: &gtk::Button, first: &gtk::Button) {
        // The dialog holds its window for as long as it shows.
        let me = self.clone();
        let hold = RefCell::new(Some(me));
        self.dialog.connect_closed(move |_| {
            if let Some(me) = hold.take() {
                me.done();
            }
        });
        macro_rules! on {
            (|$m:ident| $f:expr) => {{
                let me = Rc::downgrade(self);
                move |_| {
                    if let Some($m) = me.upgrade() {
                        $f;
                    }
                }
            }};
        }
        self.run.connect_clicked(on!(|m| m.start()));
        add.connect_clicked(on!(|m| m.add()));
        first.connect_clicked(on!(|m| m.add()));
        self.rename.connect_clicked(on!(|m| {
            glib::spawn_future_local(async move { m.rename().await });
        }));
        self.delete.connect_clicked(on!(|m| {
            glib::spawn_future_local(async move { m.delete().await });
        }));
        let me = Rc::downgrade(self);
        self.list.connect_row_selected(move |_, row| {
            if let Some(m) = me.upgrade().filter(|m| !m.quiet.get()) {
                m.selected(row.map_or(usize::MAX, |r| r.index() as usize));
            }
        });
        let me = Rc::downgrade(self);
        self.list.connect_row_activated(move |_, _| {
            if let Some(m) = me.upgrade() {
                m.start();
            }
        });
        // The list follows the text a moment after the person stops to type.
        let (me, wait) = (Rc::downgrade(self), Rc::new(Cell::new(0u32)));
        self.text.buffer().connect_changed(move |_| {
            let Some(m) = me.upgrade().filter(|m| !m.quiet.get()) else { return };
            m.foreign();
            wait.set(wait.get() + 1);
            let (n, wait, me) = (wait.get(), wait.clone(), me.clone());
            glib::timeout_add_local_once(std::time::Duration::from_millis(500), move || {
                if let Some(m) = me.upgrade().filter(|_| wait.get() == n) {
                    m.take();
                }
            });
        });
    }

    fn words(&self) -> String {
        let b = self.text.buffer();
        b.text(&b.start_iter(), &b.end_iter(), true).to_string()
    }

    /// Says at once when the file cannot hold a letter, because the save would stop at it.
    fn foreign(&self) {
        let bad = self.project.borrow().foreign(&self.words());
        if let Some(c) = bad {
            self.warning.set_title(&t("The macros of this file cannot hold the letter “{}”.").replace("{}", &c.to_string()));
        }
        self.warning.set_revealed(bad.is_some());
    }

    /// The text that shows goes into the project.
    fn take(&self) {
        let Some((l, n)) = self.now.borrow().clone() else { return };
        let text = self.words();
        let new = self.project.borrow_mut().change(&l, &n, &text);
        if new {
            self.changed.set(true);
            if *self.rows.borrow() != rows(&self.project.borrow()) {
                self.fill();
            }
        }
    }

    /// Makes the rows of the list new. The row that is selected stays.
    fn fill(&self) {
        let new = rows(&self.project.borrow());
        let at = self.list.selected_row().and_then(|r| self.rows.borrow().get(r.index() as usize).cloned());
        self.quiet.set(true);
        self.list.remove_all();
        for r in &new {
            let (name, key) = match &r.makro {
                Some(x) => (x.name.clone(), x.key.map(|k| if k.is_uppercase() { format!("Ctrl+Shift+{k}") } else { format!("Ctrl+{}", k.to_uppercase()) })),
                None => (r.module.1.clone(), None),
            };
            let line = gtk::Box::builder().spacing(8).build();
            let l = gtk::Label::builder().label(&name).xalign(0.0).hexpand(true).ellipsize(pango::EllipsizeMode::End).build();
            if r.makro.is_some() {
                line.append(&gtk::Image::builder().icon_name("media-playback-start-symbolic").accessible_role(gtk::AccessibleRole::Presentation).margin_start(8).build());
            } else {
                l.add_css_class("heading");
            }
            line.append(&l);
            if let Some(k) = key {
                let k = gtk::Label::new(Some(&k));
                k.add_css_class("dim-label");
                line.append(&k);
            }
            self.list.append(&line);
        }
        self.body.set_visible_child_name(if new.is_empty() { "none" } else { "list" });
        // The same macro, or its module when the macro has another name now.
        let i = at.and_then(|a| new.iter().position(|r| *r == a).or_else(|| new.iter().position(|r| r.module == a.module)));
        self.rows.replace(new);
        self.list.select_row(i.and_then(|i| self.list.row_at_index(i as i32)).as_ref());
        self.quiet.set(false);
        self.buttons();
    }

    fn row(&self) -> Option<Row> {
        self.list.selected_row().and_then(|r| self.rows.borrow().get(r.index() as usize).cloned())
    }

    fn buttons(&self) {
        let row = self.row();
        let kind = row.as_ref().and_then(|r| self.project.borrow().modules.iter().find(|m| m.library == r.module.0 && m.name == r.module.1).map(|m| m.kind));
        self.run.set_sensitive(row.is_some_and(|r| r.makro.is_some()));
        self.rename.set_sensitive(matches!(kind, Some(ModuleKind::Code | ModuleKind::Class)));
        self.delete.set_sensitive(kind.is_some_and(|k| k != ModuleKind::Document));
    }

    fn selected(&self, i: usize) {
        let Some(r) = self.rows.borrow().get(i).cloned() else { return self.buttons() };
        if self.now.borrow().as_ref() != Some(&r.module) {
            self.take();
            let p = self.project.borrow();
            let Some(m) = p.modules.iter().find(|m| m.library == r.module.0 && m.name == r.module.1) else { return };
            self.quiet.set(true);
            let b = self.text.buffer();
            b.begin_irreversible_action();
            b.set_text(&if p.locked { t("The author of this file locked the text of the macros with a password.") } else { shown(&p, m) });
            b.end_irreversible_action();
            self.quiet.set(false);
            self.now.replace(Some(r.module.clone()));
            drop(p);
            self.foreign();
        }
        if let (Some(x), false) = (&r.makro, self.project.borrow().locked) {
            mark(&self.text, line_of(&self.words(), &x.name));
        }
        self.buttons();
    }

    /// Selects the first macro of a module, or the module when it has none.
    fn select(&self, name: &str) {
        let of = |r: &Row| r.module.1 == name;
        let i = self.rows.borrow().iter().position(|r| of(r) && r.makro.is_some()).or_else(|| self.rows.borrow().iter().position(of));
        self.list.select_row(i.and_then(|i| self.list.row_at_index(i as i32)).as_ref());
    }

    fn add(&self) {
        self.take();
        let new = self.project.borrow_mut().add();
        let Some(name) = new else { return };
        self.changed.set(true);
        self.fill();
        self.select(&name);
        // The empty line in the new macro waits for the first words.
        let line = self.words().lines().position(|l| l.split(' ').next().is_some_and(|w| w.eq_ignore_ascii_case("sub"))).unwrap_or(0) + 1;
        let b = self.text.buffer();
        if let Some(i) = b.iter_at_line(line as i32) {
            b.place_cursor(&i);
        }
        self.text.grab_focus();
    }

    async fn rename(&self) {
        let Some(r) = self.row() else { return };
        self.take();
        let e = gtk::Entry::builder().text(&r.module.1).activates_default(true).max_length(31).build();
        ui::name(&e, "Name of the module");
        let d = adw::AlertDialog::builder().heading(t("Rename the module")).body(t("Use letters, digits and “_”. The first one is a letter.")).extra_child(&e).close_response("cancel").default_response("ok").build();
        d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("Rename"))]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        let (p, dd, old) = (self.project.borrow().clone(), d.downgrade(), r.module.clone());
        e.connect_changed(move |e| {
            if let Some(d) = dd.upgrade() {
                d.set_response_enabled("ok", e.text() == old.1 || p.good_name(&old.0, &e.text()));
            }
        });
        d.set_focus(Some(&e));
        if d.choose_future(Some(&self.dialog)).await != "ok" {
            return;
        }
        let to = e.text().to_string();
        let done = self.project.borrow_mut().rename(&r.module.0, &r.module.1, &to);
        if done {
            self.changed.set(true);
            self.now.replace(Some((r.module.0, to.clone())));
            self.fill();
            self.select(&to);
        }
    }

    async fn delete(&self) {
        let Some(r) = self.row() else { return };
        let title = t("Delete the module “{}”?").replace("{}", &r.module.1);
        let d = adw::AlertDialog::builder().heading(title).body(t("All macros in it go away. You cannot undo this.")).close_response("cancel").default_response("cancel").build();
        d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("Delete"))]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Destructive);
        if d.choose_future(Some(&self.dialog)).await != "ok" {
            return;
        }
        let done = self.project.borrow_mut().remove(&r.module.0, &r.module.1);
        if done {
            self.changed.set(true);
            self.now.replace(None);
            self.fill();
            self.list.select_row(self.list.row_at_index(0).as_ref());
        }
    }

    fn start(&self) {
        let Some(x) = self.row().and_then(|r| r.makro) else { return };
        let Some(w) = self.doc.upgrade() else { return };
        // The text of the last moment counts.
        self.done();
        self.dialog.close();
        glib::spawn_future_local(async move { run_macro(&w, &x.module, &x.name, Vec::new(), None).await });
    }

    /// Gives the changes to the document.
    fn done(&self) {
        self.take();
        if self.changed.replace(false) {
            if let Some(w) = self.doc.upgrade() {
                changed(&w, self.project.borrow().clone());
            }
        }
    }
}
