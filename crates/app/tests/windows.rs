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

fn all_in(w: &impl IsA<gtk::Widget>) -> Vec<gtk::Widget> {
    let mut l: Vec<gtk::Widget> = vec![w.clone().upcast()];
    let mut i = 0;
    while i < l.len() {
        let mut c = l[i].first_child();
        while let Some(x) = c {
            c = x.next_sibling();
            l.push(x);
        }
        i += 1;
    }
    l
}

/// Presses a button of the dialog that shows, by its label.
#[track_caller]
fn press(w: &DocWin, label: &str) {
    for _ in 0..200 {
        spin(20);
        let Some(d) = w.win.visible_dialog() else { continue };
        if let Some(b) = all_in(&d).into_iter().filter_map(|x| x.downcast::<gtk::Button>().ok()).find(|b| b.is_mapped() && b.label().is_some_and(|l| l == label)) {
            b.emit_clicked();
            spin(60);
            return;
        }
    }
    panic!("no button {label}: {:?}", says(w));
}

/// Asks for a macro as the window does, and does not wait for its end.
fn start(w: &Rc<DocWin>, name: &'static str) {
    let w = w.clone();
    glib::spawn_future_local(async move { voffice_app::macros::run_macro(&w, "Module1", name, Vec::new(), None).await });
}

/// What the dialog says, for a test that fails.
fn says(w: &DocWin) -> Vec<String> {
    w.win.visible_dialog().map(|d| all_in(&d)).unwrap_or_default().into_iter().filter_map(|x| x.downcast::<gtk::Label>().ok()).map(|l| l.text().to_string()).collect()
}

#[track_caller]
fn quiet(w: &DocWin) {
    for _ in 0..200 {
        spin(20);
        if w.win.visible_dialog().is_none() && w.win.content().is_some_and(|c| c.is_sensitive()) {
            return;
        }
    }
    panic!("the macro does not end: {:?}", says(w));
}

/// A dialog of a macro: its controls work, and the macro hears of them.
fn macro_dialog(app: &adw::Application, of: impl Fn(&DocWin) -> String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files/dialog.odt");
    let w = open(app, &path);
    start(&w, "Order");
    press(&w, "Allow until the file closes");
    shows(&w, "Order");
    let d = w.win.visible_dialog().unwrap();
    // It cannot be done before there is a name: the macro turns the button on when it hears of the letters.
    let entry = find::<gtk::Entry>(&d, |_| true);
    let ok = find::<gtk::Button>(&d, |b| b.label().is_some_and(|l| l == "OK"));
    assert!(!ok.is_sensitive());
    entry.set_text("Ravi");
    until(|| ok.is_sensitive());
    assert!(says(&w).contains(&"4 letters".to_string()), "{:?}", says(&w));
    find::<gtk::DropDown>(&d, |_| true).set_selected(1);
    let radio = |t: &str| find::<gtk::CheckButton>(&d, |b| b.label().is_some_and(|l| l == t));
    radio("By post").set_active(true);
    radio("Large").set_active(true);
    assert!(!radio("Small").is_active());
    press(&w, "OK");
    quiet(&w);
    assert_eq!(of(&w), "Order: Ravi, Pune, 11");
    w.ed.undo();
    // Escape and the button of the window say Cancel.
    start(&w, "Order");
    shows(&w, "Order");
    w.win.visible_dialog().unwrap().close();
    quiet(&w);
    assert_eq!(of(&w), "Order");
    // The macro ends with its dialog.
    start(&w, "Order");
    shows(&w, "Order");
    find::<gtk::Button>(&w.win.visible_dialog().unwrap(), |b| b.label().is_some_and(|l| l == "Stop")).emit_clicked();
    quiet(&w);
    close(&w);
}

fn until(f: impl Fn() -> bool) {
    for _ in 0..200 {
        spin(20);
        if f() {
            return;
        }
    }
    panic!("it does not happen");
}

fn shows(w: &DocWin, title: &str) {
    until(|| w.win.visible_dialog().is_some_and(|d| d.title() == title && d.is_mapped()));
}

#[track_caller]
fn find<T: IsA<gtk::Widget>>(d: &adw::Dialog, f: impl Fn(&T) -> bool) -> T {
    all_in(d).into_iter().filter_map(|x| x.downcast::<T>().ok()).find(|x| f(x)).expect("the control")
}

/// A button in a document starts its macro, after a yes for the file.
fn button(app: &adw::Application, file: &str, of: impl Fn(&DocWin) -> String) {
    let w = open(app, &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(file));
    let first = of(&w);
    assert!(!first.contains("Asha"));
    // A press beside the button goes to the text. The button is somewhere under the top. A sheet moves when a press is on a cell
    // at the edge, so the search there stays near the corner.
    let mut at = None;
    let (rows, columns) = if file.ends_with(".ods") { (6..14, 8..20) } else { (1..60, 1..60) };
    'all: for y in rows {
        for x in columns.clone() {
            w.ed.tap(f64::from(x) * 16.0, f64::from(y) * 10.0);
            spin(1);
            if w.win.visible_dialog().is_some() {
                at = Some((f64::from(x) * 16.0 + 4.0, f64::from(y) * 10.0 + 4.0));
                break 'all;
            }
        }
    }
    let (x, y) = at.expect("no button starts a macro");
    press(&w, "Keep them off");
    quiet(&w);
    assert_eq!(of(&w), first);
    w.ed.tap(x, y);
    press(&w, "Allow until the file closes");
    quiet(&w);
    until(|| of(&w).contains("Asha: Sign"));
    w.ed.undo();
    assert_eq!(of(&w), first);
    // Now without a question.
    w.ed.tap(x, y);
    until(|| of(&w).contains("Asha: Sign"));
    quiet(&w);
    // The macro of the other button is not there: the window says so.
    let said = |w: &DocWin| all_in(&w.win).into_iter().filter_map(|x| x.downcast::<gtk::Label>().ok()).any(|l| l.text().contains("has no macro with the name"));
    assert!(!said(&w));
    for k in 1..60 {
        w.ed.tap(x + if file.ends_with(".odt") { f64::from(k) * 8.0 } else { 0.0 }, y + if file.ends_with(".odt") { 0.0 } else { f64::from(k) * 8.0 });
        quiet(&w);
        if said(&w) {
            break;
        }
    }
    assert!(said(&w), "nothing says that the macro is missing");
    close(&w);
}

/// The macros of a file: off, then a question, the messages, an error, and Stop.
fn macros(app: &adw::Application, file: &str, of: impl Fn(&DocWin) -> String) {
    let w = open(app, &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(file));
    assert!(voffice_app::macros::note(&w).is_some(), "the window says nothing about the macros");
    let first = of(&w);

    // No: nothing runs.
    start(&w, "Greet");
    press(&w, "Keep them off");
    quiet(&w);
    assert_eq!(of(&w), first);
    assert!(voffice_app::macros::note(&w).is_some());

    // The list of the menu starts the first macro, with a yes for this time.
    gtk::prelude::WidgetExt::activate_action(&w.win, "win.macros", None).expect("the command");
    press(&w, "Run");
    press(&w, "Allow until the file closes");
    press(&w, "Yes");
    press(&w, "OK");
    quiet(&w);
    assert!(of(&w).contains("Asha"), "{}", of(&w));
    assert!(voffice_app::macros::note(&w).is_none());
    assert!(w.dirty());
    w.ed.undo();
    assert!(!of(&w).contains("Asha"));
    assert!(!w.ed.can().0);

    // The functions of the macros work in formulas now.
    assert!(!file.ends_with(".ods") || (!first.contains("42") && of(&w).contains("42")), "{}", of(&w));

    // Now without a question. No changes nothing.
    start(&w, "Greet");
    press(&w, "No");
    quiet(&w);
    assert!(!w.ed.can().0, "a macro that changed nothing left a step");

    // An error shows its line.
    start(&w, "Broken");
    press(&w, "Show the line");
    let d = w.win.visible_dialog().expect("the list of the macros");
    let text = all_in(&d).into_iter().find_map(|x| x.downcast::<gtk::TextView>().ok()).expect("the text");
    let marked = text.buffer().selection_bounds().map(|(a, b)| a.slice(&b).to_string()).unwrap_or_default();
    assert_eq!(marked.trim(), "x = x / 0");
    answer(&w, false);

    // A macro with no end.
    start(&w, "Endless");
    press(&w, "Stop");
    quiet(&w);
    let gone = Rc::downgrade(&w);
    close(&w);
    drop(w);
    spin(300);
    assert!(gone.upgrade().is_none(), "the closed window stays in memory");

    // The yes ended with the file.
    let w = open(app, &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/files").join(file));
    assert!(voffice_app::macros::note(&w).is_some(), "the yes did not end");
    close(&w);
}

/// A person writes the first macro of a file. It runs without a question, and the next save asks for a name that can hold it.
fn write_macro(app: &adw::Application, file: &Path, text: &str, of: impl Fn(&DocWin) -> String) {
    let w = open(app, file);
    assert!(voffice_app::macros::note(&w).is_none());
    gtk::prelude::WidgetExt::activate_action(&w.win, "win.macros", None).expect("the command");
    press(&w, "Write a macro");
    spin(50);
    let d = w.win.visible_dialog().expect("the macros");
    let view = all_in(&d).into_iter().find_map(|x| x.downcast::<gtk::TextView>().ok()).expect("the text");
    let b = view.buffer();
    let now = b.text(&b.start_iter(), &b.end_iter(), true).to_string();
    assert!(now.contains("Sub Macro1()") && !now.contains("Attribute"), "{now}");
    b.set_text(text);
    press(&w, "Run");
    quiet(&w);
    assert!(of(&w).contains("written by a macro"), "{}", of(&w));
    assert!(voffice_app::macros::note(&w).is_none() && w.dirty());
    let (format, copy) = { let o = w.origin.borrow(); (o.format.clone(), o.as_copy) };
    assert!(documents_core::macros::store::language(&format!("a.{format}")).is_some(), "{format}");
    assert_eq!(copy, !file.to_string_lossy().ends_with(&format));
    let origin = w.origin.borrow().clone();
    let mut made = None;
    w.ed.with_content(&mut |c| made = Some(voffice_files::prepare(c, &origin, &format!("a.{format}"))));
    let made = made.expect("the document").expect("a save");
    let p = documents_core::macros::read(&made.bytes).expect("the macros are in the file");
    assert!(p.modules.iter().any(|m| m.text.contains("written by a macro")));
    w.origin.borrow_mut().macros = None;
    close(&w);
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
    let text = |w: &DocWin| {
        let mut t = String::new();
        w.ed.with_content(&mut |c| {
            t = match c {
                voffice_files::Content::Word(d) => d.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n"),
                voffice_files::Content::Sheet(b) => (0..3).map(|c| b.sheet().display(0, c) + "\n" + &b.sheet().display(1, c)).collect::<Vec<_>>().join("\n"),
                _ => String::new(),
            }
        });
        t
    };
    for (name, file) in [("macros-word", "macros.odt"), ("macros-sheet", "macros.ods")] {
        if name.contains(&filter) {
            println!("test {name} ...");
            macros(&app, file, text);
            println!("test {name} ... ok");
            n += 1;
        }
    }
    let vba = "Sub Macro1()\n    ActiveDocument.Paragraphs(1).Range.Text = \"written by a macro\"\nEnd Sub\n";
    let cell = "Sub Macro1()\n    Range(\"A1\").Value = \"written by a macro\"\nEnd Sub\n";
    for (name, file, words) in [("macros-write-word", "complex/complex.docx", vba), ("macros-write-sheet", "complex/complex.xlsx", cell)] {
        if name.contains(&filter) {
            println!("test {name} ...");
            write_macro(&app, &fixture(file), words, text);
            println!("test {name} ... ok");
            n += 1;
        }
    }
    if "macros-dialog".contains(&filter) {
        println!("test macros-dialog ...");
        macro_dialog(&app, text);
        println!("test macros-dialog ... ok");
        n += 1;
    }
    for (name, file) in [("macros-button-word", "button.odt"), ("macros-button-sheet", "button.ods")] {
        if name.contains(&filter) {
            println!("test {name} ...");
            button(&app, file, text);
            println!("test {name} ... ok");
            n += 1;
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    println!("\ntest result: ok. {n} passed; 0 failed");
}
