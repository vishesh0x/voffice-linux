//! Settings and the list of keyboard shortcuts.
//!
//! One INI file (`settings.ini` in the config folder), group `Voffice`.
//! Keys: `look`, `author`, `default-format-word|sheet|slides`, `autosave`,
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

pub fn apply() {
    adw::StyleManager::default().set_color_scheme(match get("look").as_deref() {
        Some("light") => adw::ColorScheme::ForceLight,
        Some("dark") => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}

fn combo(title: &str, labels: &[String], selected: u32, f: impl Fn(u32) + 'static) -> adw::ComboRow {
    let row = adw::ComboRow::builder().title(title).model(&gtk::StringList::new(&labels.iter().map(String::as_str).collect::<Vec<_>>())).build();
    row.set_selected(selected);
    row.connect_selected_notify(move |r| f(r.selected()));
    row
}

pub fn show(app: &adw::Application) {
    let d = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder().title(&*t("Look")).description(&*t("The pages of your documents stay white in both.")).build();
    let looks = [t("As the system").into_owned(), t("Light").into_owned(), t("Dark").into_owned()];
    let at = match get("look").as_deref() { Some("light") => 1, Some("dark") => 2, _ => 0 };
    g.add(&combo(&t("Colours"), &looks, at, |i| {
        set("look", ["system", "light", "dark"][i.min(2) as usize]);
        apply();
    }));
    let unit_labels = [t("Millimetres").into_owned(), t("Centimetres").into_owned(), t("Inches").into_owned()];
    let at = match units() { "cm" => 1, "in" => 2, _ => 0 };
    g.add(&combo(&t("Units"), &unit_labels, at, |i| set("units", ["mm", "cm", "in"][i.min(2) as usize])));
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
    let auto = adw::SwitchRow::builder().title(&*t("Save automatically")).subtitle(&*t("Only files that already have a name. A save that would leave something out still asks first.")).active(autosave()).build();
    auto.connect_active_notify(|r| set("autosave", if r.is_active() { "true" } else { "false" }));
    g.add(&auto);
    let every = adw::SpinRow::with_range(1.0, 60.0, 1.0);
    every.set_title(&t("Minutes between automatic saves"));
    every.set_value(autosave_minutes() as f64);
    every.connect_value_notify(|r| set("autosave-minutes", &format!("{}", r.value() as u64)));
    g.add(&every);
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
    page.add(&g);
    d.add(&page);
    d.present(app.active_window().as_ref());
}

type Part = (&'static str, &'static [(&'static str, &'static str)]);

const KEYS: [Part; 5] = [
    (
        "Files",
        &[
            ("New document", "<Control>n"),
            ("Library", "<Control><Shift>n"),
            ("Open", "<Control>o"),
            ("Save", "<Control>s"),
            ("Save as", "<Control><Shift>s"),
            ("Print", "<Control>p"),
            ("Close the window", "<Control>w"),
            ("Quit", "<Control>q"),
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
        ],
    ),
    (
        "Documents",
        &[
            ("Bold", "<Control>b"),
            ("Italic", "<Control>i"),
            ("Underline", "<Control>u"),
            ("Strikethrough", "<Control><Shift>x"),
            ("Superscript", "<Control>period"),
            ("Subscript", "<Control>comma"),
            ("Larger text", "<Control>bracketright"),
            ("Smaller text", "<Control>bracketleft"),
            ("Clear formats", "<Control>backslash"),
            ("Heading 1 to 4", "<Control><Alt>1"),
            ("Body text", "<Control><Alt>0"),
            ("Bulleted list", "<Control><Shift>8"),
            ("Numbered list", "<Control><Shift>7"),
            ("More indent", "<Control>m"),
            ("Less indent", "<Control><Shift>m"),
            ("Left, centre, right, justify", "<Control>l"),
            ("Link", "<Control>k"),
            ("Comment", "<Control><Alt>m"),
            ("Footnote", "<Control><Alt>f"),
            ("Page break", "<Control>Return"),
            ("Record changes", "<Control><Shift>e"),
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
            ("New slide", "<Control>m"),
            ("Duplicate", "<Control>d"),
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
