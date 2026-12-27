//! Mail merge: a letter with fields such as «Name», and a list from a sheet or a CSV file. The rules are in the core.

use super::WordView;
use crate::i18n::t;
use crate::ui;
use adw::prelude::*;
use documents_core::edit::word::Kind;
use documents_core::office_more::{merge_doc, merge_doc_field_names, merge_file_names, merge_mark, merge_sheet};
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use voffice_files::{disk, Content, Origin};

/// The list: its file, the names of its columns and its records.
struct List {
    file: String,
    names: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl List {
    fn record(&self, i: usize) -> Vec<(String, String)> {
        self.names.iter().cloned().zip(self.rows[i].iter().cloned()).collect()
    }
}

pub struct Merge {
    pub root: gtk::Widget,
    row: gtk::Box,
    pick: gtk::Button,
    field: gtk::MenuButton,
    look: gtk::Button,
    finish: gtk::MenuButton,
    list: RefCell<Option<Rc<List>>>,
    busy: Cell<bool>,
}

impl Merge {
    pub fn new() -> Merge {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        row.add_css_class("format-bar");
        let l = gtk::Label::builder().label(&*t("Mail merge")).margin_start(8).margin_end(6).build();
        l.add_css_class("words");
        let pick = ui::text_button("Choose the list…", "A sheet or a CSV file. Its first row has the names of the fields.", "ed.merge-list");
        let field = ui::word_menu("Insert a field", "Puts a field at the caret. Each letter has the words of its own record there.", &[]);
        let look = ui::text_button("Look at the letters", "Shows the letter for each record", "ed.merge-look");
        let finish = ui::word_menu("Make the letters", "All letters in one document, or a file for each", &[("One new document", "ed.merge-one"), ("A file for each record…", "ed.merge-files")]);
        let close = ui::icon_button("window-close-symbolic", "Close the mail merge", "ed.merge");
        for w in [l.upcast_ref::<gtk::Widget>(), pick.upcast_ref(), field.upcast_ref(), look.upcast_ref(), finish.upcast_ref(), close.upcast_ref()] {
            row.append(w);
        }
        let root = ui::sideways(&row, "Mail merge");
        root.set_visible(false);
        Merge { root: root.upcast(), row, pick, field, look, finish, list: RefCell::new(None), busy: Cell::new(false) }
    }

    fn sync(&self) {
        let l = self.list.borrow();
        let some = l.as_ref().is_some_and(|l| !l.rows.is_empty());
        self.pick.set_label(&match &*l {
            Some(l) => format!("{} · {}", l.file, l.rows.len()),
            None => t("Choose the list…").into_owned(),
        });
        self.row.set_sensitive(!self.busy.get());
        self.field.set_sensitive(l.is_some());
        self.look.set_sensitive(some);
        self.finish.set_sensitive(some);
        if let Some(l) = &*l {
            let m = gio::Menu::new();
            for n in &l.names {
                let item = gio::MenuItem::new(Some(&n.replace('_', "__")), None);
                item.set_action_and_target_value(Some("ed.merge-field"), Some(&n.to_variant()));
                m.append_item(&item);
            }
            self.field.set_menu_model(Some(&m));
        }
    }
}

pub fn add(v: &Rc<WordView>) {
    let on = |name: &str, f: fn(&Rc<WordView>)| {
        let me = Rc::downgrade(v);
        ui::action(&v.actions, name, move || {
            if let Some(v) = me.upgrade() {
                f(&v);
            }
        });
    };
    on("merge", |v| {
        let on = !v.merge.root.is_visible();
        v.merge.root.set_visible(on);
        v.merge.sync();
        v.canvas.grab_focus();
        if on && v.merge.list.borrow().is_none() {
            v.host.say(&t("Choose a sheet or a CSV file. Its first row has the names of the fields."));
        }
    });
    on("merge-list", pick);
    on("merge-look", look);
    on("merge-one", one);
    on("merge-files", files);
    let me = Rc::downgrade(v);
    ui::action_with(&v.actions, "merge-field", move |name| {
        if let Some(v) = me.upgrade() {
            v.edit(|e| e.insert(&merge_mark(name), Kind::Other));
            v.canvas.grab_focus();
        }
    });
}

fn pick(v: &Rc<WordView>) {
    let v = v.clone();
    glib::spawn_future_local(async move {
        let kinds = ui::filters(&[("Sheets and CSV files", &["xlsx", "xlsm", "xls", "ods", "csv", "tsv"])]);
        let d = v.host.dialog("Choose the list");
        d.set_filters(Some(&kinds));
        let Ok(f) = d.open_future(v.host.window().as_ref()).await else { return };
        let Some(path) = f.path() else { return };
        read(&v, path).await;
    });
}

/// Reads the list from a file.
pub async fn read(v: &Rc<WordView>, path: PathBuf) {
    let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let r = gio::spawn_blocking(move || {
        let (c, _) = voffice_files::open(&path, None).map_err(|e| e.to_string())?;
        let Content::Sheet(w) = c else { return Err(String::new()) };
        // The first sheet with records: a file can start with a sheet of explanations.
        let all = (0..w.book.sheets.len()).map(|i| merge_sheet(&w, i));
        Ok(all.into_iter().find(|l| !l.1.is_empty()).unwrap_or_default())
    })
    .await
    .unwrap_or_else(|_| Err(String::new()));
    match r {
        Ok((names, rows)) if !rows.is_empty() => {
            v.host.say(&t("Records in the list: {n}").replace("{n}", &rows.len().to_string()));
            v.merge.list.replace(Some(Rc::new(List { file, names, rows })));
            v.merge.sync();
        }
        Err(e) if !e.is_empty() => ui::tell(&v.canvas, &t("This list cannot be used"), &e).await,
        _ => ui::tell(&v.canvas, &t("This list cannot be used"), &t("The file has no records. The first row needs the names of the fields, and each row after it is one record.")).await,
    }
}

/// The list, when the letter has a field from it. Else a person hears what is missing.
fn ready(v: &Rc<WordView>) -> Option<Rc<List>> {
    let l = v.merge.list.borrow().clone()?;
    let used = merge_doc_field_names(&v.ed.borrow().doc);
    let known = |n: &String| l.names.iter().any(|k| k.trim().to_lowercase() == n.trim().to_lowercase());
    if !used.iter().any(known) {
        v.host.say(&t("Put a field from the list in the text first."));
        return None;
    }
    let lost: Vec<&String> = used.iter().filter(|n| !known(n)).collect();
    if !lost.is_empty() {
        let l = lost.iter().map(|n| format!("«{n}»")).collect::<Vec<_>>().join(", ");
        v.host.say(&format!("{} {l}", t("These fields are not in the list and stay as they are:")));
    }
    Some(l)
}

fn look(v: &Rc<WordView>) {
    let Some(l) = ready(v) else { return };
    let d = adw::Dialog::builder().title(&*t("The letters")).content_width(560).content_height(760).build();
    let bar = adw::HeaderBar::new();
    let picture = gtk::Picture::builder().can_shrink(true).content_fit(gtk::ContentFit::Contain).vexpand(true).margin_start(12).margin_end(12).margin_bottom(12).build();
    let title = gtk::Label::builder().css_classes(["folio"]).build();
    let at = Rc::new(Cell::new(0usize));
    let doc = Rc::new(v.ed.borrow().doc.clone());
    let show: Rc<dyn Fn()> = {
        let (l, at, title, picture) = (l.clone(), at.clone(), title.clone(), picture.clone());
        Rc::new(move || {
            let i = at.get();
            title.set_label(&format!("{} / {}", i + 1, l.rows.len()));
            let one = merge_doc(&doc, &[l.record(i)]);
            picture.set_paintable(crate::editor::first_page(Content::Word(Box::new(one)), 1000.0).map(crate::editor::texture).as_ref());
            picture.set_alternative_text(Some(&l.rows[i].join(", ")));
        })
    };
    let step = |icon: &str, tip: &str, by: isize| {
        let b = gtk::Button::builder().icon_name(icon).tooltip_text(&*t(tip)).build();
        ui::name(&b, tip);
        let (l, at, show) = (l.clone(), at.clone(), show.clone());
        b.connect_clicked(move |_| {
            at.set((at.get() + l.rows.len()).saturating_add_signed(by) % l.rows.len());
            show();
        });
        b
    };
    bar.pack_start(&step("go-previous-symbolic", "The letter before", -1));
    bar.pack_start(&step("go-next-symbolic", "The next letter", 1));
    bar.pack_end(&title);
    let tv = adw::ToolbarView::new();
    picture.add_css_class("letter");
    tv.add_css_class("letters");
    tv.add_top_bar(&bar);
    tv.set_content(Some(&picture));
    d.set_child(Some(&tv));
    show();
    d.present(Some(&v.canvas));
}

/// The name of the letter without its ending.
fn base(v: &WordView) -> String {
    let title = v.host.window().and_then(|w| w.title()).map(|t| t.trim_start_matches("• ").to_string()).unwrap_or_default();
    std::path::Path::new(&title).file_stem().map(|s| s.to_string_lossy().into_owned()).filter(|s| !s.is_empty()).unwrap_or_else(|| t("Letter").into_owned())
}

fn one(v: &Rc<WordView>) {
    let Some(l) = ready(v) else { return };
    let Some(app) = v.host.window().and_then(|w| w.application()).and_downcast::<adw::Application>() else { return };
    let records: Vec<_> = (0..l.rows.len()).map(|i| l.record(i)).collect();
    let doc = merge_doc(&v.ed.borrow().doc, &records);
    let ext = crate::settings::default_format(voffice_files::Family::Word).unwrap_or("docx");
    match crate::window::show(&app, Content::Word(Box::new(doc)), Origin::new_file(ext), &format!("{} ({})", base(v), t("letters"))) {
        Ok(w) => {
            w.not_in_a_file();
            w.win.present();
        }
        Err(e) => v.host.say(&e),
    }
}

/// The formats that a file for each record can have.
const FORMATS: [(&str, &str); 3] = [("pdf", "PDF document"), ("docx", "Word document"), ("odt", "OpenDocument text")];

fn files(v: &Rc<WordView>) {
    let Some(l) = ready(v) else { return };
    let v = v.clone();
    glib::spawn_future_local(async move {
        let group = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).css_classes(["boxed-list"]).build();
        let combo = |title: &str, all: &[String]| {
            let r = adw::ComboRow::builder().title(&*t(title)).model(&ui::texts(&all.iter().map(String::as_str).collect::<Vec<_>>())).build();
            group.append(&r);
            r
        };
        let format = combo("Kind of file", &FORMATS.map(|f| t(f.1).into_owned()));
        let name = combo("Name of each file", &l.names);
        let d = adw::AlertDialog::builder().heading(&*t("A file for each record")).body(t("Files to make: {n}").replace("{n}", &l.rows.len().to_string())).extra_child(&group).default_response("ok").close_response("cancel").build();
        d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("Choose the folder…"))]);
        d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
        if d.choose_future(Some(&v.canvas)).await != "ok" {
            return;
        }
        let ext = FORMATS[(format.selected() as usize).min(FORMATS.len() - 1)].0;
        let names = merge_file_names(&base(&v), &l.names, &l.rows, l.names.get(name.selected() as usize).map(String::as_str));
        let pick = v.host.dialog("Folder for the letters");
        let Some(dir) = pick.select_folder_future(v.host.window().as_ref()).await.ok().and_then(|f| f.path()) else { return };
        let paths: Vec<PathBuf> = names.iter().map(|n| dir.join(format!("{n}.{ext}"))).collect();
        let there = paths.iter().filter(|p| p.exists()).count();
        if there > 0 {
            let body = t("Files with the same name in this folder: {n}").replace("{n}", &there.to_string());
            if ui::choose(&v.canvas, &t("Write over these files?"), &body, &[("cancel", &t("Cancel"), adw::ResponseAppearance::Default), ("ok", &t("Write over them"), adw::ResponseAppearance::Destructive)]).await != "ok" {
                return;
            }
        }
        v.merge.busy.set(true);
        v.merge.sync();
        let doc = v.ed.borrow().doc.clone();
        let mut fault = None;
        let mut done = 0;
        for (i, p) in paths.iter().enumerate() {
            v.host.say(&t("Letter {i} of {n}…").replace("{i}", &(i + 1).to_string()).replace("{n}", &paths.len().to_string()));
            // The window stays alive between two letters.
            glib::timeout_future(std::time::Duration::from_millis(1)).await;
            let one = merge_doc(&doc, &[l.record(i)]);
            if let Err(e) = write(one, p, ext, &names[i]) {
                fault = Some(format!("{}: {e}", p.file_name().map(|n| n.to_string_lossy()).unwrap_or_default()));
                break;
            }
            done += 1;
        }
        v.merge.busy.set(false);
        v.merge.sync();
        v.host.say(&t("Letters made: {n}").replace("{n}", &done.to_string()));
        if let Some(e) = fault {
            ui::tell(&v.canvas, &t("Not all letters were made"), &e).await;
        }
    });
}

fn write(doc: documents_core::doc::Doc, path: &std::path::Path, ext: &str, title: &str) -> Result<(), String> {
    let bytes = if ext == "pdf" {
        voffice_draw::export::pdf(&mut voffice_draw::export::DocPages::new(&doc), title)?
    } else {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        voffice_files::prepare(&mut Content::Word(Box::new(doc)), &Origin::new_file(ext).core, &name).map_err(|e| e.to_string())?.bytes
    };
    disk::write(path, &bytes).map(|_| ()).map_err(|e| e.to_string())
}
