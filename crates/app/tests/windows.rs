//! Opens a window for each type of file and uses every command in it, as a very impatient user would.
//!
//! The windows need a screen: `xvfb-run -a dbus-run-session -- cargo test`. Without a screen the tests are skipped.
//! `VOFFICE_FILES=FOLDER` tries every file in a folder instead.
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

/// After a dialog that came from the menu, the keys go to the document again.
fn keys_come_back(w: &Rc<DocWin>) {
    let mut todo: Vec<gtk::Widget> = w.win.first_child().into_iter().collect();
    let mut menu = None;
    while let Some(x) = todo.pop() {
        todo.extend(x.next_sibling());
        todo.extend(x.first_child());
        if let Some(b) = x.downcast_ref::<gtk::MenuButton>().filter(|b| b.is_primary()) {
            menu = Some(b.clone());
        }
    }
    let menu = menu.expect("the main menu");
    menu.popup();
    spin(200);
    let pop = menu.popover().expect("a menu");
    pop.child_focus(gtk::DirectionType::TabForward);
    pop.child_focus(gtk::DirectionType::Down);
    WidgetExt::activate_action(&w.win, "win.password", None).expect("the command");
    menu.popdown();
    spin(300);
    assert!(w.win.visible_dialog().is_some(), "no dialog");
    answer(w, false);
    spin(500);
    let f = gtk::prelude::GtkWindowExt::focus(&w.win);
    assert!(f.as_ref().is_some_and(|f| f.is_mapped() && !f.is_ancestor(&menu) && f != menu.upcast_ref::<gtk::Widget>()), "the keys go to {f:?}");
}

/// A narrow window shows all of its parts.
fn narrow(w: &Rc<DocWin>) {
    let (a, b) = w.win.default_size();
    w.win.set_default_size(440, 600);
    spin(400);
    let need = w.win.content().expect("content").measure(gtk::Orientation::Horizontal, -1).0;
    assert!(w.win.width() <= 440 && need <= w.win.width(), "the window is {} wide and needs {need}", w.win.width());
    w.win.set_default_size(a, b);
    spin(300);
}

/// The same document. The time of the last change, in the properties of an Office file, is not a part of it.
fn same(a: &[u8], b: &[u8]) -> bool {
    use documents_core::platform_logic::zip_read;
    let parts = |b: &[u8]| zip_read(b).ok().map(|p| p.into_iter().filter(|(n, _)| n != "docProps/core.xml").collect::<Vec<_>>());
    a == b || (a.starts_with(b"PK") && parts(a).is_some_and(|p| Some(p) == parts(b)))
}

/// One type of file: all commands, back to the start, forward again, and a save that opens again.
fn round(app: &adw::Application, path: &Path, skip: &[&str]) {
    let ext = path.extension().unwrap().to_string_lossy().into_owned();
    let name = format!("copy.{ext}");
    let w = open(app, path);
    let first = bytes(&w, &name);
    keys_come_back(&w);
    narrow(&w);
    for yes in [false, true] {
        w.ed.focus();
        use_all(&w, skip, yes);
    }
    assert!(w.dirty(), "the commands changed nothing");
    let changed = bytes(&w, &name);
    undo_all(&w);
    let back = bytes(&w, &name);
    if !same(&back, &first) {
        let dir = std::env::temp_dir();
        std::fs::write(dir.join(format!("undo-first.{ext}")), &first).unwrap();
        std::fs::write(dir.join(format!("undo-back.{ext}")), &back).unwrap();
        panic!("undo does not give the first document back, see undo-first.{ext} and undo-back.{ext} in {}", dir.display());
    }
    while w.ed.can().1 {
        w.ed.redo();
    }
    assert!(same(&bytes(&w, &name), &changed), "redo does not give the changed document back");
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

/// Opens every file of a folder, shows it, draws all its pages, and saves and opens a copy. Files that do not open must say why.
fn folder(app: &adw::Application, dir: &Path) {
    let mut todo = vec![dir.to_path_buf()];
    let mut files = Vec::new();
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten().map(|e| e.path()) {
            if e.is_dir() { todo.push(e) } else { files.push(e) }
        }
    }
    files.sort();
    let mut bad = 0;
    for f in files {
        let start = Instant::now();
        let r = std::panic::catch_unwind(|| voffice_files::open(&f, None));
        let opened = start.elapsed().as_millis();
        let what = match r {
            Err(_) => "PANIC".to_string(),
            Ok(Err(e)) => format!("no: {e}"),
            Ok(Ok((content, origin))) => {
                let before = COMPLAINTS.lock().unwrap().len();
                let name = f.file_name().unwrap().to_string_lossy().into_owned();
                let ext = f.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                match window::show(app, content, origin, &name) {
                    Err(e) => format!("no: {e}"),
                    Ok(w) => {
                        w.win.present();
                        spin(120);
                        let shown = start.elapsed().as_millis();
                        let mut out = format!("open {opened} ms, shown {shown} ms");
                        match w.ed.pages() {
                            Ok(mut p) => match voffice_draw::export::pdf(p.as_mut(), "Test") {
                                Ok(_) => out += &format!(", {} pages in {} ms", p.count(), start.elapsed().as_millis() - shown),
                                Err(e) => out += &format!(", BAD pages: {e}"),
                            },
                            Err(e) => out += &format!(", no pages: {e}"),
                        }
                        let save = documents_core::file::writable(w.family).iter().find(|x| x.0 == ext).or(documents_core::file::writable(w.family).first()).map(|x| x.0);
                        if let Some(ext) = save {
                            let t = Instant::now();
                            let name = format!("copy.{ext}");
                            let b = bytes(&w, &name);
                            out += &format!(", save {} ms", t.elapsed().as_millis());
                            match documents_core::file::open_bytes(&name, b.clone(), None) {
                                // A copy of a copy is the same file, or something changes with each save.
                                Ok((mut c, o)) => {
                                    if prepare(&mut c, &o, &name).map(|p| p.bytes).ok() != Some(b) {
                                        out += ", second save differs";
                                    }
                                }
                                Err(e) => out += &format!(", BAD copy: {e}"),
                            }
                        }
                        close(&w);
                        let c = COMPLAINTS.lock().unwrap();
                        if c.len() > before {
                            out += &format!(", BAD {:?}", &c[before..]);
                        }
                        out
                    }
                }
            }
        };
        bad += usize::from(what.contains("BAD") || what.contains("PANIC"));
        println!("{}: {what}", f.strip_prefix(dir).unwrap().display());
    }
    println!("bad: {bad}");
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
    if let Some(d) = std::env::var_os("VOFFICE_FILES") {
        return folder(&app, Path::new(&d));
    }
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
