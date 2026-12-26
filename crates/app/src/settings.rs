//! Settings and the list of keyboard shortcuts.
//!
//! One INI file (`settings.ini` in the config folder), group `Voffice`.
//! Keys: `language`, `zoom`, `spelling`, `spelling-languages`, `presenter`, `presenter-notes`, `look`, `author`, `default-format-word|sheet|slides`, `autosave`,
//! `autosave-minutes`, `units`. A missing or wrong value falls back to the
//! default, so a hand-edited file can never break the program.

use crate::i18n::t;
use crate::ui;
use adw::prelude::*;
use gtk::glib;
use std::path::PathBuf;
use voffice_files::Family;

fn file() -> PathBuf {
    glib::user_config_dir().join("voffice/settings.ini")
}

pub fn get(key: &str) -> Option<String> {
    let k = glib::KeyFile::new();
    k.load_from_file(file(), glib::KeyFileFlags::NONE).ok()?;
    k.string("Voffice", key).ok().map(|s| s.to_string())
}

pub fn set(key: &str, v: &str) {
    let k = glib::KeyFile::new();
    let _ = k.load_from_file(file(), glib::KeyFileFlags::KEEP_COMMENTS);
    if v.is_empty() {
        let _ = k.remove_key("Voffice", key);
    } else {
        k.set_string("Voffice", key, v);
    }
    if let Some(d) = file().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = k.save_to_file(file());
}

/// The name put on comments and recorded changes: the setting when given,
/// else the name of the user on this computer.
pub fn author() -> String {
    if let Some(n) = get("author").map(|s| s.trim().to_string()).filter(|s| !s.is_empty()) {
        return n;
    }
    let n = glib::real_name().to_string_lossy().trim().to_string();
    if n.is_empty() || n == "Unknown" { glib::user_name().to_string_lossy().into_owned() } else { n }
}

/// The format a new file of this family is first offered in Save As.
pub fn default_format(family: Family) -> Option<&'static str> {
    let key = match family {
        Family::Word => "default-format-word",
        Family::Sheet => "default-format-sheet",
        Family::Slides => "default-format-slides",
        Family::Pdf | Family::Picture => return None,
    };
    let want = get(key)?;
    voffice_files::writable(family).iter().find(|(e, _)| *e == want && *e != "epub").map(|(e, _)| *e)
}

pub fn autosave() -> bool {
    get("autosave").is_some_and(|v| v == "true")
}

/// Minutes between automatic saves, 1 to 60.
pub fn autosave_minutes() -> u64 {
    get("autosave-minutes").and_then(|v| v.parse().ok()).filter(|n| (1..=60).contains(n)).unwrap_or(5)
}

/// The unit lengths are shown in: "mm", "cm" or "in".
pub fn units() -> &'static str {
    match get("units").as_deref() {
        Some("cm") => "cm",
        Some("in") => "in",
        _ => "mm",
    }
}

/// Points to the chosen unit, and back. Documents store points.
pub fn from_pt(pt: f32) -> f64 {
    let mm = f64::from(pt) * 25.4 / 72.0;
    match units() {
        "cm" => mm / 10.0,
        "in" => mm / 25.4,
        _ => mm,
    }
}

pub fn to_pt(v: f64) -> f32 {
    let mm = match units() {
        "cm" => v * 10.0,
        "in" => v * 25.4,
        _ => v,
    };
    (mm * 72.0 / 25.4) as f32
}

/// The longest margin the page setup offers, in the chosen unit.
pub fn margin_max() -> f64 {
    match units() {
        "cm" => 15.0,
        "in" => 6.0,
        _ => 150.0,
    }
}

/// The languages of the interface.
const LANGUAGES: [(&str, &str); 7] = [("en", "English"), ("de", "Deutsch"), ("es", "Español"), ("fr", "Français"), ("pt_BR", "Português (Brasil)"), ("hi", "हिन्दी"), ("id", "Bahasa Indonesia")];

/// The size of the pages when a document opens.
pub fn first_zoom() -> crate::strip::Zoom {
    match get("zoom").as_deref() {
        Some("width") => crate::strip::Zoom::Width,
        Some("page") => crate::strip::Zoom::Page,
        _ => crate::strip::Zoom::Percent(100.0),
    }
}

/// The same, but a page (`page` points wide) that is wider than the view (`view` pixels) gets the width of the view.
pub fn first_zoom_in(page: f64, view: f64) -> crate::strip::Zoom {
    use crate::strip::{Zoom, PAD, PX};
    match first_zoom() {
        Zoom::Percent(p) if page * PX * p / 100.0 + 2.0 * PAD > view => Zoom::Width,
        z => z,
    }
}

pub fn apply() {
    adw::StyleManager::default().set_color_scheme(match get("look").as_deref() {
        Some("light") => adw::ColorScheme::ForceLight,
        Some("dark") => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}

fn combo(title: &str, labels: &[String], selected: u32, f: impl Fn(u32) + 'static) -> adw::ComboRow {
    let row = adw::ComboRow::builder().title(&*t(title)).model(&ui::texts(&labels.iter().map(String::as_str).collect::<Vec<_>>())).build();
    row.set_selected(selected);
    row.connect_selected_notify(move |r| f(r.selected()));
    row
}

pub fn show(app: &adw::Application) {
    let d = adw::PreferencesDialog::builder().title(&*t("Settings")).build();
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder().title(&*t("Appearance")).description(&*t("The pages of your documents stay white in both.")).build();
    let looks = [t("As the system").into_owned(), t("Light").into_owned(), t("Dark").into_owned()];
    let at = match get("look").as_deref() { Some("light") => 1, Some("dark") => 2, _ => 0 };
    g.add(&combo(&t("Colours"), &looks, at, |i| {
        set("look", ["system", "light", "dark"][i.min(2) as usize]);
        apply();
    }));
    let unit_labels = [t("Millimetres").into_owned(), t("Centimetres").into_owned(), t("Inches").into_owned()];
    let at = match units() { "cm" => 1, "in" => 2, _ => 0 };
    g.add(&combo(&t("Units"), &unit_labels, at, |i| set("units", ["mm", "cm", "in"][i.min(2) as usize])));
    let zooms = ["", "width", "page"];
    let at = zooms.iter().position(|z| get("zoom").as_deref() == Some(*z)).unwrap_or(0) as u32;
    g.add(&combo(&t("Size of the pages at the start"), &["100 %".to_string(), t("Fit width").into_owned(), t("Fit page").into_owned()], at, move |i| set("zoom", zooms[(i as usize).min(2)])));
    let mut names = vec![t("As the system").into_owned()];
    names.extend(LANGUAGES.iter().map(|l| l.1.to_string()));
    let at = get("language").and_then(|c| LANGUAGES.iter().position(|l| l.0 == c)).map_or(0, |i| i + 1) as u32;
    let row = combo(&t("Language of Voffice"), &names, at, |i| set("language", (i as usize).checked_sub(1).and_then(|i| LANGUAGES.get(i)).map_or("", |l| l.0)));
    row.set_subtitle(&t("Voffice uses it after the next start."));
    g.add(&row);
    page.add(&g);

    let g = adw::PreferencesGroup::builder().title(&*t("Saving")).build();
    for (family, key, title) in [
        (Family::Word, "default-format-word", t("New documents save as")),
        (Family::Sheet, "default-format-sheet", t("New sheets save as")),
        (Family::Slides, "default-format-slides", t("New slides save as")),
    ] {
        let formats: Vec<&(&str, &str)> = voffice_files::writable(family).iter().filter(|(e, _)| *e != "epub" && !documents_core::save_loss::holds_macros(&format!(".{e}"))).collect();
        let labels: Vec<String> = formats
            .iter()
            .map(|(e, _)| {
                let name = match *e {
                    "docx" => t("Word document"),
                    "odt" => t("OpenDocument text"),
                    "rtf" => t("Rich text"),
                    "md" => t("Markdown"),
                    "txt" => t("Plain text"),
                    "html" => t("Web page"),
                    "xlsx" => t("Excel workbook"),
                    "ods" => t("OpenDocument spreadsheet"),
                    "csv" => t("CSV, the current sheet only"),
                    "pptx" => t("PowerPoint presentation"),
                    "odp" => t("OpenDocument presentation"),
                    _ => t("File"),
                };
                format!("{name} (.{e})")
            })
            .collect();
        let at = default_format(family).and_then(|want| formats.iter().position(|(e, _)| *e == want)).unwrap_or(0) as u32;
        let exts: Vec<&str> = formats.iter().map(|(e, _)| *e).collect();
        g.add(&combo(&title, &labels, at, move |i| {
            if let Some(e) = exts.get(i as usize) {
                set(key, e);
            }
        }));
    }
    let auto = adw::SwitchRow::builder().title(&*t("Auto-save to the original file")).subtitle(&*t("Only files that already have a name. A save that would leave something out still asks first.")).active(autosave()).build();
    auto.connect_active_notify(|r| set("autosave", if r.is_active() { "true" } else { "false" }));
    g.add(&auto);
    let every = adw::SpinRow::with_range(1.0, 60.0, 1.0);
    every.set_title(&t("Minutes between automatic saves"));
    every.set_value(autosave_minutes() as f64);
    every.connect_value_notify(|r| set("autosave-minutes", &format!("{}", r.value() as u64)));
    g.add(&every);
    page.add(&g);

    page.add(&spelling());

    let g = adw::PreferencesGroup::builder().title(&*t("Slide show")).build();
    let two = adw::SwitchRow::builder().title(&*t("Presenter view with two screens")).subtitle(&*t("Your notes, the next slide and the time on your screen, the slides on the other one.")).active(get("presenter").as_deref() != Some("off")).build();
    two.connect_active_notify(|r| set("presenter", if r.is_active() { "" } else { "off" }));
    g.add(&two);
    page.add(&g);

    let g = adw::PreferencesGroup::builder().title(&*t("About you")).build();
    let name = adw::EntryRow::builder().title(&*t("Your name")).text(get("author").unwrap_or_default()).build();
    name.set_show_apply_button(true);
    name.connect_apply(|r| set("author", r.text().trim()));
    name.connect_changed(|r| {
        if r.text().trim().is_empty() {
            set("author", "");
        }
    });
    g.add(&name);
    page.add(&g);

    let g = adw::PreferencesGroup::builder().title(&*t("Files")).build();
    let clear = adw::ActionRow::builder().title(&*t("Recent files")).subtitle(&*t("Voffice keeps this list on this computer only.")).build();
    let b = gtk::Button::builder().label(&*t("Clear the list")).valign(gtk::Align::Center).build();
    b.connect_clicked(|b| {
        let paths: Vec<std::path::PathBuf> = voffice_files::recent::Recent::load().entries.iter().filter(|e| !e.starred).map(|e| e.path.clone()).collect();
        crate::desktop::forget_recents(paths.iter().map(|p| p.as_path()));
        voffice_files::recent::Recent::load().clear();
        crate::library::refresh();
        b.set_sensitive(false);
    });
    clear.add_suffix(&b);
    g.add(&clear);
    let n = crate::macros::allowed_files();
    let macros = adw::ActionRow::builder().title(&*t("Macros")).subtitle(t("Files that may always run their macros: {}").replace("{}", &n.to_string())).build();
    let b = gtk::Button::builder().label(&*t("Turn all off")).valign(gtk::Align::Center).sensitive(n > 0).build();
    b.connect_clicked(move |b| {
        crate::macros::forget_all();
        b.set_sensitive(false);
    });
    macros.add_suffix(&b);
    g.add(&macros);
    page.add(&g);
    d.add(&page);
    d.present(app.active_window().as_ref());
}

/// The spell check: on or off, which languages, and the person's own words.
fn spelling() -> adw::PreferencesGroup {
    use crate::spelling;
    let g = adw::PreferencesGroup::builder().title(&*t("Spelling")).build();
    let on = adw::SwitchRow::builder().title(&*t("Mark wrong words while you type")).active(spelling::on()).build();
    on.connect_active_notify(|r| spelling::turn(r.is_active()));
    g.add(&on);
    let there: Vec<String> = voffice_files::dictionaries::list().into_iter().map(|d| d.code).collect();
    if there.is_empty() {
        let sub = t("Install one with your software manager: search for “hunspell” and your language. You can also put the .aff and .dic files here:");
        let dir = voffice_files::dictionaries::own_dir().unwrap_or_default();
        g.add(&adw::ActionRow::builder().title(&*t("No dictionary found on this computer.")).subtitle(format!("{sub} {}", dir.display())).use_markup(false).subtitle_selectable(true).build());
    } else {
        let langs = adw::ExpanderRow::builder().title(&*t("Languages")).build();
        let now = std::rc::Rc::new(std::cell::RefCell::new(spelling::languages(&there)));
        let line = |l: &[String]| if l.is_empty() { t("None").into_owned() } else { l.iter().map(|c| spelling::name_of(c)).collect::<Vec<_>>().join(", ") };
        langs.set_subtitle(&line(&now.borrow()));
        for code in there {
            let r = adw::SwitchRow::builder().title(spelling::name_of(&code)).active(now.borrow().contains(&code)).build();
            let (now, row) = (now.clone(), langs.downgrade());
            r.connect_active_notify(move |r| {
                let mut n = now.borrow_mut();
                n.retain(|c| *c != code);
                if r.is_active() {
                    n.push(code.clone());
                }
                spelling::set_languages(&n);
                if let Some(l) = row.upgrade() {
                    l.set_subtitle(&line(&n));
                }
            });
            langs.add_row(&r);
        }
        g.add(&langs);
    }
    let own = adw::ExpanderRow::builder().title(&*t("My words")).build();
    let words = voffice_files::dictionaries::own_words();
    let count = |n: usize| format!("{n}");
    own.set_subtitle(&count(words.len()));
    let list = std::rc::Rc::new(std::cell::RefCell::new(words));
    let add = adw::EntryRow::builder().title(&*t("Add a word")).show_apply_button(true).build();
    own.add_row(&add);
    let show = {
        let (list, own) = (list.clone(), own.downgrade());
        std::rc::Rc::new(move |w: String| {
            let r = adw::ActionRow::builder().title(&w).use_markup(false).build();
            let b = gtk::Button::builder().icon_name("user-trash-symbolic").valign(gtk::Align::Center).css_classes(["flat"]).build();
            ui::name(&b, &format!("{}: {w}", t("Remove")));
            let (list, own2, r2) = (list.clone(), own.clone(), r.downgrade());
            b.connect_clicked(move |_| {
                list.borrow_mut().retain(|x| *x != w);
                let _ = spelling::set_own(list.borrow().clone());
                if let (Some(own), Some(r)) = (own2.upgrade(), r2.upgrade()) {
                    own.remove(&r);
                    own.set_subtitle(&count(list.borrow().len()));
                }
            });
            r.add_suffix(&b);
            if let Some(own) = own.upgrade() {
                own.add_row(&r);
            }
        })
    };
    list.borrow().iter().cloned().for_each(|w| show(w));
    let own2 = own.downgrade();
    add.connect_apply(move |r| {
        let w = r.text().trim().to_string();
        r.set_text("");
        if w.is_empty() || list.borrow().contains(&w) {
            return;
        }
        list.borrow_mut().push(w.clone());
        let _ = spelling::set_own(list.borrow().clone());
        if let Some(o) = own2.upgrade() {
            o.set_subtitle(&count(list.borrow().len()));
        }
        show(w);
    });
    g.add(&own);
    g
}

type Part = (&'static str, &'static [(&'static str, &'static str)]);

const KEYS: [Part; 5] = [
    (
        "Files",
        &[
            ("New document", "<Control>n"),
            ("Files", "<Control><Shift>n"),
            ("Open", "<Control>o"),
            ("Save", "<Control>s"),
            ("Save as", "<Control><Shift>s"),
            ("Print", "<Control>p"),
            ("Close the window", "<Control>w"),
            ("Quit", "<Control>q"),
            ("Help", "F1"),
        ],
    ),
    (
        "Every document",
        &[
            ("Undo", "<Control>z"),
            ("Redo", "<Control><Shift>z"),
            ("Find", "<Control>f"),
            ("Replace", "<Control>h"),
            ("Next match", "F3"),
            ("Previous match", "<Shift>F3"),
            ("Sidebar", "F9"),
            ("Full screen", "F11"),
            ("Zoom in", "<Control>plus"),
            ("Zoom out", "<Control>minus"),
            ("Real size", "<Control>0"),
            ("Settings", "<Control>comma"),
        ],
    ),
    (
        "Documents",
        &[
            ("Bold", "<Control>b"),
            ("Italic", "<Control>i"),
            ("Underline", "<Control>u"),
            ("Strikethrough", "<Control><Shift>x"),
            ("Superscript", "<Control><Shift>p"),
            ("Subscript", "<Control><Shift>b"),
            ("Larger text", "<Control>bracketright"),
            ("Smaller text", "<Control>bracketleft"),
            ("Clear formatting", "<Control>backslash"),
            ("Heading 1 to 4", "<Control><Alt>1"),
            ("Body", "<Control><Alt>0"),
            ("Bulleted list", "<Control><Shift>8"),
            ("Numbered list", "<Control><Shift>7"),
            ("Increase indent", "<Control>m"),
            ("Decrease indent", "<Control><Shift>m"),
            ("Left, centre, right, justify", "<Control>l"),
            ("Link", "<Control>k"),
            ("Comment", "<Control><Alt>m"),
            ("Footnote", "<Control><Alt>f"),
            ("Page break", "<Control>Return"),
            ("Track changes", "<Control><Shift>e"),
            ("Check spelling and grammar", "F7"),
            ("Change case", "<Shift>F3"),
            ("Paste without formats", "<Control><Shift>v"),
        ],
    ),
    (
        "Sheets",
        &[
            ("Edit the cell", "F2"),
            ("Sum", "<Alt>equal"),
            ("Fill down", "<Control>d"),
            ("Fill right", "<Control>r"),
            ("Select the column", "<Control>space"),
            ("Select the row", "<Shift>space"),
            ("Next sheet", "<Control>Page_Down"),
            ("Previous sheet", "<Control>Page_Up"),
            ("End of the data", "<Control>Down"),
            ("Date of today", "<Control>semicolon"),
        ],
    ),
    (
        "Slides",
        &[
            ("Start the slide show", "F5"),
            ("Start from this slide", "<Shift>F5"),
            ("Show with notes in two windows", "<Alt>F5"),
            ("New slide", "<Control>m"),
            ("Duplicate", "<Control>d"),
            ("Group", "<Control>g"),
            ("Ungroup", "<Control><Shift>g"),
            ("Move an object", "Left"),
            ("Edit the text of an object", "Return"),
        ],
    ),
];

pub fn shortcuts(app: &adw::Application) {
    let w = gtk::ShortcutsWindow::builder().modal(true).build();
    let s = gtk::ShortcutsSection::builder().section_name("all").visible(true).max_height(14).build();
    for (title, keys) in KEYS {
        let g = gtk::ShortcutsGroup::builder().title(&*t(title)).build();
        for (label, k) in keys {
            g.add_shortcut(&gtk::ShortcutsShortcut::builder().title(&*t(label)).accelerator(*k).build());
        }
        s.add_group(&g);
    }
    w.add_section(&s);
    w.set_transient_for(app.active_window().as_ref());
    w.present();
    let _ = ui::separator;
}
