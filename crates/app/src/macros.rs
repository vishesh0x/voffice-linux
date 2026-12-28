//! Macros of a document: the list with their text, the question before the first one runs, and the messages that a macro shows.
//!
//! The engine and the rules (nothing starts by itself, no files, no network, no other programs) are in voffice-core. Here is
//! only what the person sees.

use crate::editor::Pressed;
use crate::macro_dialog::Shown;
use crate::ui;
use crate::window::DocWin;
use adw::prelude::*;
use documents_core::macros::cells::Functions;
use documents_core::macros::policy::{wants, Answered, Permit, Policy, Want};
use documents_core::macros::press::Missing;
use documents_core::macros::store;
use documents_core::macros::remote::{remote, Remote, Reply, Talk};
use documents_core::macros::{self, Answer, Buttons, Message, Project, Sign, Start};
use gtk::{gio, glib};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

fn t(text: &str) -> String {
    crate::i18n::t(text).into_owned()
}

/// A macro that works now.
struct Run {
    window: Weak<DocWin>,
    remote: Remote,
    /// How many messages it showed.
    shown: Cell<u32>,
    /// A message of the macro waits for its answer.
    asks: Cell<bool>,
    /// The person stopped it.
    stopped: Cell<bool>,
    printed: RefCell<Vec<String>>,
    /// The dialogs of the macro that show.
    dialogs: RefCell<Vec<Rc<Shown>>>,
}

impl Run {
    fn end(&self) {
        self.stopped.set(true);
        self.remote.stop();
    }
}

thread_local! {
    static POLICY: RefCell<Option<Policy>> = const { RefCell::new(None) };
    static RUNS: RefCell<Vec<(u64, Rc<Run>)>> = const { RefCell::new(Vec::new()) };
}

fn list_of_files() -> PathBuf {
    glib::user_config_dir().join("voffice/macros.txt")
}

fn policy<T>(f: impl FnOnce(&mut Policy) -> T) -> T {
    POLICY.with(|p| {
        let mut p = p.borrow_mut();
        f(p.get_or_insert_with(|| Policy::from_text(&std::fs::read_to_string(list_of_files()).unwrap_or_default())))
    })
}

fn keep() {
    let text = policy(|p| p.to_text());
    if let Some(d) = list_of_files().parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let _ = std::fs::write(list_of_files(), text);
}

/// How many files may always run their macros.
pub fn allowed_files() -> usize {
    policy(|p| p.kept())
}

/// All macros are off again, also in the files that are open.
pub fn forget_all() {
    policy(Policy::forget_all);
    keep();
    for w in crate::window::all() {
        w.ed.own_functions(None);
        w.show_notes();
    }
}

/// Looks for macros in the file of a new window. The window is there already: a large file takes a moment.
pub fn look(w: &Rc<DocWin>) {
    let bytes = w.origin.borrow().original.clone();
    if bytes.is_empty() {
        return;
    }
    let me = Rc::downgrade(w);
    glib::spawn_future_local(async move {
        let p = gio::spawn_blocking(move || std::panic::catch_unwind(|| macros::read(&bytes)).ok().flatten()).await.ok().flatten();
        let (Some(w), Some(p)) = (me.upgrade(), p.filter(|p| !p.modules.is_empty() || !p.others.is_empty())) else { return };
        let p = Arc::new(p);
        w.macros.replace(Some(p.clone()));
        w.host.macros.set(true);
        if let Some(permit) = policy(|x| x.permit(&p)) {
            own_functions(&w, &p, &permit);
        }
        w.show_notes();
        w.refresh();
    });
}

/// The file closed: a yes for this time ends, unless another window has the same macros.
pub fn closed(w: &DocWin) {
    let Some(p) = w.macros.borrow().clone() else { return };
    let other = crate::window::all().iter().any(|o| !std::ptr::eq(&**o, w) && o.macros.borrow().as_ref().is_some_and(|q| **q == *p));
    if !other {
        policy(|x| x.closed(&p));
    }
}

/// The line over the document that says that the macros are off.
pub fn note(w: &DocWin) -> Option<(String, Option<(String, String)>)> {
    let p = w.macros.borrow().clone()?;
    (policy(|x| x.answered(&p)) == Answered::Off).then(|| (t("This file has macros. They are off."), Some((t("Macros…"), "win.macros".into()))))
}

fn own_functions(w: &DocWin, p: &Project, permit: &Permit) {
    w.ed.own_functions(Functions::new(p, permit, &w.name()));
}

fn want_text(x: Want) -> String {
    match x {
        Want::Start => t("start when the file opens or closes"),
        Want::Files => t("read, write or delete files"),
        Want::Programs => t("start other programs"),
        Want::System => t("call functions of the system"),
        Want::Network => t("connect to other computers"),
        Want::Settings => t("read settings of the computer"),
        Want::Keys => t("press keys for you"),
        Want::Macros => t("change macros"),
        Want::Hidden => t("hide what they do"),
    }
}

/// The person changed the macros of the file. They go into it at the next save.
pub fn changed(w: &Rc<DocWin>, new: Project) {
    let old = w.macros.borrow().clone().unwrap_or_default();
    policy(|x| x.changed(&old, &new));
    keep();
    let p = Arc::new(new);
    {
        let mut o = w.origin.borrow_mut();
        let to = store::format_for(&o.format);
        // A .docx cannot hold macros, so the next save asks for a name that ends in .docm.
        if let Some(f) = to.filter(|f| *f != o.format) {
            o.format = f.into();
            o.as_copy = true;
        }
        o.macros = Some(p.clone());
    }
    if let Some(y) = policy(|x| x.permit(&p)) {
        own_functions(w, &p, &y);
    }
    w.host.macros.set(true);
    w.macros.replace(Some(p));
    w.not_in_a_file();
    w.show_notes();
}

/// The yes of the person for the macros of this file: the one from before, or the answer to the question.
async fn permit(w: &Rc<DocWin>, p: &Project) -> Option<Permit> {
    if let Some(y) = policy(|x| x.permit(p)) {
        return Some(y);
    }
    let mut body = t("Macros are small programs in a file. They can change this document. In Voffice they cannot use your files, the internet or other programs. Say yes only when you know who made the file.");
    let l = wants(p);
    if !l.is_empty() {
        body.push_str("\n\n");
        body.push_str(&t("The text of these macros also wants to:"));
        l.into_iter().for_each(|x| body.push_str(&format!("\n• {}", want_text(x))));
        body.push('\n');
        body.push_str(&t("Voffice does not let them do that."));
    }
    let title = t("Let the macros in “{}” run?").replace("{}", &w.name());
    let (no, once, always) = (t("Keep them off"), t("Allow until the file closes"), t("Always allow for this file"));
    let plain = adw::ResponseAppearance::Default;
    let d = adw::AlertDialog::builder().heading(title).body(body).close_response("cancel").default_response("cancel").build();
    d.add_responses(&[("cancel", &no), ("once", &once), ("always", &always)]);
    ["once", "always"].iter().for_each(|r| d.set_response_appearance(r, plain));
    let a = d.choose_future(Some(&w.win)).await;
    if a != "once" && a != "always" {
        return None;
    }
    let y = policy(|x| x.allow(p, a == "always"));
    if a == "always" {
        keep();
    }
    own_functions(w, p, &y);
    w.show_notes();
    Some(y)
}

// -------------------------------------------------------------------- a macro works

fn run_of(id: u64) -> Option<Rc<Run>> {
    RUNS.with(|r| r.borrow().iter().find(|x| x.0 == id).map(|x| x.1.clone()))
}

/// Stops the macro of a window. False: none works there.
pub fn stop(w: &DocWin) -> bool {
    RUNS.with(|r| {
        let r = r.borrow();
        let hit = r.iter().find(|x| x.1.window.upgrade().is_some_and(|o| std::ptr::eq(&*o, w)));
        hit.inspect(|x| x.1.end()).is_some()
    })
}

/// A button in the document is pressed. False: no macro belongs to it.
pub fn pressed(w: &Rc<DocWin>, x: Pressed) -> bool {
    let Some(p) = w.macros.borrow().clone() else { return false };
    match x.press.find(&p, &x.module) {
        Ok(f) => {
            let w = w.clone();
            glib::spawn_future_local(async move { run_macro(&w, &f.start.module, &f.start.name, f.args, Some((x.name, x.text))).await });
        }
        Err(Missing::Nothing) => return false,
        Err(Missing::Elsewhere) => w.say(&t("This button starts a macro that is not in the file.")),
        Err(Missing::Name(n)) => w.say(&t("The file has no macro with the name “{}”.").replace("{}", &n)),
    }
    true
}

/// Runs a macro. What it does is one step for undo. `button`: the name and the words of the button that starts it.
pub async fn run_macro(w: &Rc<DocWin>, module: &str, name: &str, args: Vec<String>, button: Option<(String, String)>) {
    thread_local!(static NEXT: Cell<u64> = const { Cell::new(0) });
    let Some(p) = w.macros.borrow().clone() else { return };
    let Some(permit) = permit(w, &p).await else { return };
    let busy = RUNS.with(|r| r.borrow().iter().any(|x| x.1.window.ptr_eq(&Rc::downgrade(w))));
    w.ed.commit();
    let Some(mut work) = (if busy { None } else { w.ed.macro_work() }) else {
        w.say(&t("Macros do not run in this kind of document yet."));
        return;
    };
    let id = NEXT.with(|n| n.replace(n.get() + 1));
    let (far, screen) = remote(move |t| {
        glib::idle_add_once(move || heard(id, t));
    });
    let run = Rc::new(Run { window: Rc::downgrade(w), remote: far, shown: Cell::new(0), asks: Cell::new(false), stopped: Cell::new(false), printed: RefCell::default(), dialogs: RefCell::default() });
    RUNS.with(|r| r.borrow_mut().push((id, run.clone())));
    // Nobody types into the document while the macro has it.
    let content = w.win.content();
    if let Some(c) = &content {
        c.set_sensitive(false);
    }
    let wait = adw::AlertDialog::builder().heading(t("The macro “{}” is working…").replace("{}", name)).close_response("wait").can_close(false).build();
    wait.add_responses(&[("stop", &t("Stop"))]);
    wait.connect_response(None, move |_, r| {
        if let (Some(run), "stop") = (run_of(id), r) {
            run.end();
        }
    });
    let (d, win) = (wait.clone(), w.win.clone());
    glib::timeout_add_local(Duration::from_millis(600), move || match run_of(id) {
        None => glib::ControlFlow::Break,
        Some(r) if r.asks.get() || !r.dialogs.borrow().is_empty() => glib::ControlFlow::Continue,
        Some(_) => {
            d.present(Some(&win));
            glib::ControlFlow::Break
        }
    });
    let (q, module, macro_name, file) = (p.clone(), module.to_string(), name.to_string(), w.name());
    let r = gio::spawn_blocking(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let start = Start { args: &args, pressed: button.as_ref().map(|b| (b.0.as_str(), b.1.as_str())), ..Start::new(&q, &permit, &module, &macro_name) };
        let out = work.run(&start, &file, screen);
        (out, work)
    })
    .await;
    // What the macro said last is still on its way.
    glib::timeout_future(Duration::from_millis(1)).await;
    RUNS.with(|r| r.borrow_mut().retain(|x| x.0 != id));
    run.dialogs.take().iter().for_each(|d| d.close());
    ui::shut(&wait);
    if let Some(c) = &content {
        c.set_sensitive(true);
    }
    w.ed.focus();
    let Ok((out, work)) = r else {
        w.say(&t("The macro stopped because of a fault in Voffice. The document is as it was."));
        return;
    };
    w.ed.macro_done(work);
    let printed = run.printed.take();
    match out.failure {
        Some(_) if run.stopped.get() => w.say(&t("The macro stopped.")),
        // A limit stopped it.
        Some(f) if f.number < 0 => ui::tell(&w.win, &t("The macro stopped"), &f.text).await,
        Some(f) => {
            let mut body = f.text.clone();
            if f.line > 0 {
                body.push_str("\n\n");
                body.push_str(&t("Module {module}, line {line}.").replace("{module}", &f.module).replace("{line}", &f.line.to_string()));
            }
            body.push_str("\n\n");
            body.push_str(&t("Undo takes back what the macro did until then."));
            let (ok, see) = (t("OK"), t("Show the line"));
            let plain = adw::ResponseAppearance::Default;
            let mut l = vec![("cancel", ok.as_str(), plain)];
            if f.line > 0 && !p.locked {
                l.push(("see", see.as_str(), plain));
            }
            if ui::choose(&w.win, &t("The macro stopped with an error"), &body, &l).await == "see" {
                crate::macro_list::show(w, Some((f.module, f.line)));
            }
        }
        None if !printed.is_empty() => ui::tell(&w.win, &t("The macro is done"), &printed.join("\n")).await,
        None => w.say(&t("The macro “{}” is done.").replace("{}", name)),
    }
    if out.save {
        w.save().await;
    }
}

/// Something that a macro said.
fn heard(id: u64, talk: Talk) {
    let Some(run) = run_of(id) else { return };
    let Some(w) = run.window.upgrade() else { return run.remote.stop() };
    match talk {
        Talk::Status(s) => w.say(&s),
        Talk::Print(s) => {
            let mut l = run.printed.borrow_mut();
            // Only the end of a very long output shows.
            if l.len() >= 200 {
                l.remove(0);
            }
            l.push(s);
        }
        Talk::Open(d, x) => {
            let (a, b) = (Rc::downgrade(&run), Rc::downgrade(&run));
            let say = move |e| {
                if let Some(r) = a.upgrade() {
                    r.remote.event(e);
                }
            };
            let stop = move || {
                if let Some(r) = b.upgrade() {
                    r.end();
                }
            };
            let from = t("From a macro in “{}”").replace("{}", &w.name());
            let s = Shown::open(&w.win, d, *x, &from, say, stop);
            run.dialogs.borrow_mut().push(s);
        }
        Talk::Change(d, c) => {
            let s = run.dialogs.borrow().iter().find(|s| s.id == d).cloned();
            if let Some(s) = s {
                s.change(*c);
            }
        }
        Talk::Close(d) => {
            let s = run.dialogs.borrow().iter().position(|s| s.id == d);
            if let Some(i) = s {
                let s = run.dialogs.borrow_mut().remove(i);
                s.close();
            }
        }
        Talk::Message(m) => {
            glib::spawn_future_local(async move {
                run.asks.set(true);
                let a = message(&w, &run, &m).await;
                run.asks.set(false);
                run.remote.answer(Reply::Button(a));
            });
        }
        Talk::Ask { text, title, now } => {
            glib::spawn_future_local(async move {
                run.asks.set(true);
                let a = ask(&w, &run, &text, &title, &now).await;
                run.asks.set(false);
                run.remote.answer(Reply::Text(a));
            });
        }
    }
}

/// Says that the words come from the file, so that a macro cannot pretend to be Voffice.
fn from_file(w: &DocWin) -> gtk::Label {
    let l = gtk::Label::builder().label(t("From a macro in “{}”").replace("{}", &w.name())).wrap(true).build();
    l.add_css_class("dim-label");
    l.add_css_class("caption");
    l
}

/// After some messages the person can stop a macro that never ends to ask.
fn way_out(d: &adw::AlertDialog, run: &Run) {
    run.shown.set(run.shown.get() + 1);
    if run.shown.get() > 3 {
        d.add_response("stop", &t("Stop the macro"));
        d.set_response_appearance("stop", adw::ResponseAppearance::Destructive);
    }
}

async fn message(w: &Rc<DocWin>, run: &Run, m: &Message) -> Answer {
    let l: &[(&str, &str, Answer)] = match m.buttons {
        Buttons::Ok => &[("ok", "OK", Answer::Ok)],
        Buttons::OkCancel => &[("ok", "OK", Answer::Ok), ("cancel", "Cancel", Answer::Cancel)],
        Buttons::AbortRetryIgnore => &[("abort", "Abort", Answer::Abort), ("retry", "Retry", Answer::Retry), ("ignore", "Ignore", Answer::Ignore)],
        Buttons::YesNoCancel => &[("yes", "Yes", Answer::Yes), ("no", "No", Answer::No), ("cancel", "Cancel", Answer::Cancel)],
        Buttons::YesNo => &[("yes", "Yes", Answer::Yes), ("no", "No", Answer::No)],
        Buttons::RetryCancel => &[("retry", "Retry", Answer::Retry), ("cancel", "Cancel", Answer::Cancel)],
    };
    let sign = match m.sign {
        Sign::Stop => "⛔ ",
        Sign::Warning => "⚠ ",
        _ => "",
    };
    // Escape gives the answer that takes the least.
    let close = l.iter().find(|x| x.0 == "cancel").or_else(|| l.iter().find(|x| x.0 == "no" || x.0 == "abort")).unwrap_or(&l[0]);
    let first = l.get(m.first as usize).unwrap_or(&l[0]);
    let heading = if m.title.is_empty() { w.name() } else { m.title.clone() };
    let d = adw::AlertDialog::builder().heading(format!("{sign}{heading}")).body(&m.text).extra_child(&from_file(w)).close_response(close.0).default_response(first.0).build();
    for (id, label, _) in l {
        d.add_response(id, &button(label));
    }
    way_out(&d, run);
    let a = d.choose_future(Some(&w.win)).await;
    if a == "stop" {
        run.end();
    }
    l.iter().find(|x| x.0 == a).map_or(close.2, |x| x.2)
}

fn button(label: &str) -> String {
    match label {
        "Yes" => t("Yes"),
        "No" => t("No"),
        "Cancel" => t("Cancel"),
        "Abort" => t("Abort"),
        "Retry" => t("Try again"),
        "Ignore" => t("Ignore"),
        _ => t("OK"),
    }
}

async fn ask(w: &Rc<DocWin>, run: &Run, text: &str, title: &str, now: &str) -> Option<String> {
    let heading = if title.is_empty() { w.name() } else { title.to_string() };
    let d = adw::AlertDialog::builder().heading(heading).body(text).close_response("cancel").default_response("ok").build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t("OK"))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let e = gtk::Entry::builder().text(now).activates_default(true).build();
    e.update_property(&[gtk::accessible::Property::Label(text)]);
    let col = gtk::Box::new(gtk::Orientation::Vertical, 10);
    col.append(&e);
    col.append(&from_file(w));
    d.set_extra_child(Some(&col));
    d.set_focus(Some(&e));
    way_out(&d, run);
    let a = d.choose_future(Some(&w.win)).await;
    if a == "stop" {
        run.end();
    }
    (a == "ok").then(|| e.text().to_string())
}
