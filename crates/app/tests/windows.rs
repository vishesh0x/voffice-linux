//! Opens a window for each type of file and uses every command in it, as a very impatient user would.
//!
//! The windows need a screen: `xvfb-run -a dbus-run-session -- cargo test`. Without a screen the tests are skipped.
//! A name as argument runs one test: `cargo test --test windows -- sheet`.

use adw::prelude::*;
use documents_core::file::prepare;
use gtk::{gio, glib};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use voffice_app::window::{self, DocWin};

static COMPLAINTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Lets GTK work for a time.
fn spin(ms: u64) {
    let end = Instant::now() + Duration::from_millis(ms);
    let c = glib::MainContext::default();
    while Instant::now() < end {
        if !c.iteration(false) {
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/rust/core/tests/fixtures").join(name)
}

fn open(app: &adw::Application, path: &Path) -> Rc<DocWin> {
    let (content, origin) = voffice_files::open(path, None).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let w = window::show(app, content, origin, &path.file_name().unwrap().to_string_lossy()).unwrap();
    w.win.present();
    spin(400);
    w
}

/// The bytes that a save would write now.
fn bytes(w: &DocWin, name: &str) -> Vec<u8> {
    w.ed.commit();
    let mut out = Vec::new();
    w.ed.with_content(&mut |c| out = prepare(c, &w.origin.borrow(), name).unwrap_or_else(|e| panic!("{name}: {e}")).bytes);
    out
}

/// Answers what the window asks: `yes` takes the default answer, otherwise everything closes. True when there was something.
fn answer(w: &DocWin, yes: bool) -> bool {
    let mut any = false;
    for _ in 0..6 {
        spin(30);
        let mut now = false;
        if let Some(d) = w.win.visible_dialog() {
            now = true;
            let b = d.default_widget().filter(|b| yes && b.is_sensitive());
            if !b.is_some_and(|b| b.activate()) {
                d.force_close();
            }
        }
        // File dialogs and the slide show are windows of their own.
        for t in gtk::Window::list_toplevels() {
            if let Some(t) = t.downcast_ref::<gtk::Window>().filter(|t| t.is_visible() && *t != w.win.upcast_ref::<gtk::Window>()) {
                now = true;
                t.close();
            }
        }
        if !now {
            break;
        }
        any = true;
    }
    any
}

/// What a command can get: the real values of the menus, and some that no menu has.
fn values(id: &str) -> Vec<&'static str> {
    match id {
        "tool" => vec!["pen", "note", "text", "eraser", "select"],
        "highlight" => vec!["8BD17C", "?"],
        "turn" => vec!["90", "-90", "15"],
        "functions" => vec!["SUM", "?"],
        _ => vec!["1", "0", "2", "-1", "", "?", "left", "0.00"],
    }
}

/// Every command, some with different values, and the answer yes or no to what they ask.
fn use_all(w: &Rc<DocWin>, skip: &[&str], yes: bool) {
    let g = w.ed.actions();
    let mut l = g.list_actions();
    l.sort();
    assert!(l.len() > 2, "no commands");
    for id in l.iter().filter(|i| !skip.contains(&i.as_str())) {
        if std::env::var_os("SAY").is_some() {
            eprintln!("  {id}");
        }
        let before = COMPLAINTS.lock().unwrap().len();
        match g.action_parameter_type(id) {
            None => g.activate_action(id, None),
            Some(_) => {
                for v in values(id) {
                    g.activate_action(id, Some(&v.to_variant()));
                    answer(w, yes);
                }
            }
        }
        answer(w, yes);
        let c = COMPLAINTS.lock().unwrap();
        assert!(c.len() == before, "after {id}: {:?}", &c[before..]);
    }
}

fn undo_all(w: &DocWin) {
    for _ in 0..5000 {
        if !w.ed.can().0 {
            return;
        }
        w.ed.undo();
    }
    panic!("undo has no end");
}

fn close(w: &Rc<DocWin>) {
    let c = Rc::downgrade(w);
    answer(w, false);
    w.win.destroy();
    spin(100);
    let _ = c;
}

/// One type of file: all commands, back to the start, forward again, and a save that opens again.
fn round(app: &adw::Application, path: &Path, skip: &[&str]) {
    let ext = path.extension().unwrap().to_string_lossy().into_owned();
    let name = format!("copy.{ext}");
    let w = open(app, path);
    let first = bytes(&w, &name);
    for yes in [false, true] {
        w.ed.focus();
        use_all(&w, skip, yes);
    }
    assert!(w.dirty(), "the commands changed nothing");
    let changed = bytes(&w, &name);
    undo_all(&w);
    let back = bytes(&w, &name);
    if back != first {
        let dir = std::env::temp_dir();
        std::fs::write(dir.join(format!("undo-first.{ext}")), &first).unwrap();
        std::fs::write(dir.join(format!("undo-back.{ext}")), &back).unwrap();
        panic!("undo does not give the first document back, see undo-first.{ext} and undo-back.{ext} in {}", dir.display());
    }
    while w.ed.can().1 {
        w.ed.redo();
    }
    assert!(bytes(&w, &name) == changed, "redo does not give the changed document back");
    w.ed.zoom(voffice_app::strip::Zoom::In);
    w.ed.zoom(voffice_app::strip::Zoom::Page);
    spin(100);
    let mut p = w.ed.pages().expect("pages");
    assert!(p.count() > 0);
    voffice_draw::export::pdf(p.as_mut(), "Test").expect("a PDF");
    close(&w);
    let copy = std::env::temp_dir().join(format!("voffice-test-{}-{name}", std::process::id()));
    std::fs::write(&copy, &changed).unwrap();
    let w = open(app, &copy);
    bytes(&w, &name);
    close(&w);
    std::fs::remove_file(&copy).unwrap();
}

fn main() {
    let filter = std::env::args().skip(1).find(|a| !a.starts_with('-')).unwrap_or_default();
    let dir = std::env::temp_dir().join(format!("voffice-test-{}", std::process::id()));
    for v in ["XDG_STATE_HOME", "XDG_CONFIG_HOME", "XDG_CACHE_HOME"] {
        std::env::set_var(v, dir.join(v));
    }
    if gtk::init().is_err() {
        println!("no screen: the tests of the windows are skipped");
        return;
    }
    glib::log_set_default_handler(|domain, level, text| {
        eprintln!("{level:?} {}: {text}", domain.unwrap_or(""));
        if matches!(level, glib::LogLevel::Critical | glib::LogLevel::Warning | glib::LogLevel::Error) && domain.is_some_and(|d| d.starts_with("G") || d == "Adwaita") {
            // GTK's own file dialog says this when something closes it before it has read its folder.
            if !text.starts_with("gtk_window_destroy: assertion") && !text.starts_with("gtk_box_remove: assertion") {
                COMPLAINTS.lock().unwrap().push(text.to_string());
            }
        }
    });
    // A dialog that is on its way out would get a second answer.
    gtk::Settings::default().unwrap().set_gtk_enable_animations(false);
    let app = voffice_app::app(gio::ApplicationFlags::NON_UNIQUE);
    app.register(gio::Cancellable::NONE).unwrap();
    let app = app.downcast::<adw::Application>().unwrap();
    // The clipboard and the disk of the computer stay out of it.
    let none: &[&str] = &[];
    let tests: [(&str, &str, &[&str]); 6] = [
        ("word", "complex/complex.docx", none),
        ("sheet", "complex/complex.xlsx", none),
        ("slides", "complex/complex.pptx", none),
        ("pdf", "complex/complex.pdf", none),
        ("form", "form.pdf", none),
        ("odt", "complex/complex.odt", none),
    ];
    let mut n = 0;
    for (name, file, skip) in tests {
        if name.contains(&filter) {
            println!("test {name} ...");
            round(&app, &fixture(file), skip);
            println!("test {name} ... ok");
            n += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("\ntest result: ok. {n} passed; 0 failed");
}
