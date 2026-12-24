//! Settings and the list of keyboard shortcuts.

use crate::ui;
use adw::prelude::*;
use gtk::glib;
use std::path::PathBuf;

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
    k.set_string("Voffice", key, v);
    if let Some(d) = file().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = k.save_to_file(file());
}

pub fn apply() {
    adw::StyleManager::default().set_color_scheme(match get("look").as_deref() {
        Some("light") => adw::ColorScheme::ForceLight,
        Some("dark") => adw::ColorScheme::ForceDark,
        _ => adw::ColorScheme::Default,
    });
}

pub fn show(app: &adw::Application) {
    let d = adw::PreferencesDialog::new();
    let page = adw::PreferencesPage::new();
    let g = adw::PreferencesGroup::builder().title("Look").description("The pages of your documents stay white in both.").build();
    let look = adw::ComboRow::builder().title("Colours").model(&gtk::StringList::new(&["As the system", "Light", "Dark"])).build();
    look.set_selected(match get("look").as_deref() {
        Some("light") => 1,
        Some("dark") => 2,
        _ => 0,
    });
    look.connect_selected_notify(|r| {
        set("look", ["system", "light", "dark"][r.selected().min(2) as usize]);
        apply();
    });
    g.add(&look);
    page.add(&g);
    let g = adw::PreferencesGroup::builder().title("Files").build();
    let clear = adw::ActionRow::builder().title("Recent files").subtitle("Voffice keeps this list on this computer only.").build();
    let b = gtk::Button::builder().label("Clear the list").valign(gtk::Align::Center).build();
    b.connect_clicked(|b| {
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
        let g = gtk::ShortcutsGroup::builder().title(title).build();
        for (t, k) in keys {
            g.add_shortcut(&gtk::ShortcutsShortcut::builder().title(*t).accelerator(*k).build());
        }
        s.add_group(&g);
    }
    w.add_section(&s);
    w.set_transient_for(app.active_window().as_ref());
    w.present();
    let _ = ui::separator;
}
