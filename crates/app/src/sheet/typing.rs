//! The text that is being typed in a cell. The box in the cell and the formula bar show the same text buffer.

use crate::i18n::t;
use super::{SheetView, REF_INKS};
use crate::ui;
use documents_core::edit::sheet::{Range, SheetEdit};
use documents_core::{formula_help as help, refs};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

struct State {
    sheet: usize,
    at: (u32, u32),
    /// Typed text started the entry, so the arrow keys end it.
    fresh: bool,
    old: String,
}

/// A reference that the mouse or the arrow keys put into the formula: its characters, and its corners.
#[derive(Clone, Copy)]
struct Pointed {
    from: i32,
    to: i32,
    a: (u32, u32),
    b: (u32, u32),
}

pub struct Typing {
    state: RefCell<Option<State>>,
    pub buffer: gtk::TextBuffer,
    pub cell: gtk::TextView,
    pub bar: gtk::TextView,
    name: gtk::Entry,
    ends: gtk::Box,
    hint: gtk::Box,
    list: gtk::ListBox,
    tip: gtk::Label,
    names: RefCell<Vec<String>>,
    /// The user moved in the list of functions, so Enter takes the marked one.
    chose: Cell<bool>,
    quiet: Cell<bool>,
    pointed: Cell<Option<Pointed>>,
    css: gtk::CssProvider,
    class: String,
}

thread_local! {
    static COUNT: Cell<u32> = const { Cell::new(0) };
}

impl Drop for Typing {
    fn drop(&mut self) {
        if let Some(d) = gdk::Display::default() {
            gtk::style_context_remove_provider_for_display(&d, &self.css);
        }
    }
}

impl Typing {
    pub fn new() -> Typing {
        let buffer = gtk::TextBuffer::new(None);
        for (i, c) in REF_INKS.iter().enumerate() {
            let k = crate::brand::rgba(*c);
            buffer.create_tag(Some(&format!("ref{i}")), &[("foreground-rgba", &k), ("weight", &600)]);
        }
        let make = |label: &str| {
            let t = gtk::TextView::builder().buffer(&buffer).wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).build();
            ui::name(&t, label);
            t
        };
        let cell = make("Cell text");
        cell.set_widget_name("cell-text");
        cell.add_css_class("cell-entry");
        let bar = make("Formula bar");
        bar.add_css_class("formula-text");
        let class = COUNT.with(|c| {
            c.set(c.get() + 1);
            format!("cell-entry-{}", c.get())
        });
        cell.add_css_class(&class);
        let css = gtk::CssProvider::new();
        if let Some(d) = gdk::Display::default() {
            gtk::style_context_add_provider_for_display(&d, &css, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 1);
        }
        let hint = gtk::Box::new(gtk::Orientation::Vertical, 0);
        hint.add_css_class("formula-hint");
        hint.set_visible(false);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Browse).build();
        list.add_css_class("functions");
        ui::name(&list, "Functions");
        let tip = gtk::Label::builder().xalign(0.0).wrap(true).max_width_chars(60).use_markup(true).build();
        tip.add_css_class("call-tip");
        hint.append(&list);
        hint.append(&tip);
        Typing {
            state: RefCell::new(None),
            buffer,
            cell,
            bar,
            name: gtk::Entry::builder().width_chars(9).max_width_chars(12).tooltip_text(&*t("The active cell. Type a cell or a name and press Enter to go to it.")).valign(gtk::Align::Start).build(),
            ends: gtk::Box::new(gtk::Orientation::Horizontal, 0),
            hint,
            list,
            tip,
            names: Default::default(),
            chose: Cell::new(false),
            quiet: Cell::new(false),
            pointed: Cell::new(None),
            css,
            class,
        }
    }

    fn text(&self) -> String {
        self.buffer.text(&self.buffer.start_iter(), &self.buffer.end_iter(), true).to_string()
    }

    fn cursor(&self) -> i32 {
        self.buffer.cursor_position()
    }

    /// The place of the cursor in bytes.
    fn cursor_byte(&self, text: &str) -> usize {
        text.char_indices().nth(self.cursor() as usize).map_or(text.len(), |x| x.0)
    }

    fn set_text(&self, t: &str) {
        self.quiet.set(true);
        self.buffer.set_text(t);
        self.quiet.set(false);
    }
}

/// The row over the grid: the name of the cell, the function button, and the text of the cell.
pub fn build(v: &Rc<SheetView>) -> gtk::Box {
    let t = &v.typing;
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
    row.add_css_class("formula-bar");
    ui::name(&t.name, "Name of the cell");
    t.name.add_css_class("cell-name");
    let me = v.me.clone();
    t.name.connect_activate(move |n| {
        if let Some(v) = me.upgrade() {
            use crate::editor::Editor;
            v.go(&n.text());
        }
    });
    row.append(&t.name);
    let fx = ui::text_button("ƒx", "Functions", "ed.functions");
    fx.set_valign(gtk::Align::Start);
    fx.add_css_class("fx");
    row.append(&fx);
    let no = ui::icon_button("window-close-symbolic", "Leave the cell as it was (Escape)", "ed.typing-cancel");
    let yes = ui::icon_button("object-select-symbolic", "Keep the text (Enter)", "ed.typing-keep");
    t.ends.append(&no);
    t.ends.append(&yes);
    t.ends.set_valign(gtk::Align::Start);
    t.ends.set_visible(false);
    row.append(&t.ends);
    let s = gtk::ScrolledWindow::builder().child(&t.bar).hexpand(true).propagate_natural_height(true).max_content_height(110).hscrollbar_policy(gtk::PolicyType::Never).vscrollbar_policy(gtk::PolicyType::External).build();
    s.add_css_class("formula-box");
    row.append(&s);

    v.overlay.add_overlay(&t.cell);
    v.overlay.add_overlay(&t.hint);
    t.cell.set_visible(false);
    let me = v.me.clone();
    v.overlay.connect_get_child_position(move |_, w| {
        let v = me.upgrade()?;
        if *w == *v.typing.cell.upcast_ref::<gtk::Widget>() {
            return Some(cell_box(&v));
        }
        if *w == *v.typing.hint.upcast_ref::<gtk::Widget>() {
            let c = cell_box(&v);
            let (_, nw, _, _) = w.measure(gtk::Orientation::Horizontal, -1);
            let nw = nw.min(v.overlay.width() - 8);
            let (_, nh, _, _) = w.measure(gtk::Orientation::Vertical, nw);
            let in_bar = v.typing.bar.has_focus();
            let x = if in_bar { 4 } else { c.x().clamp(0, (v.overlay.width() - nw).max(0)) };
            let y = if in_bar { 2 } else { c.y() + c.height() + 4 };
            // Above the cell when there is no room below it.
            let y = if !in_bar && y + nh > v.overlay.height() { (c.y() - nh - 4).max(0) } else { y };
            return Some(gdk::Rectangle::new(x, y, nw, nh));
        }
        None
    });

    for w in [&t.cell, &t.bar] {
        let k = gtk::EventControllerKey::new();
        k.set_propagation_phase(gtk::PropagationPhase::Capture);
        let me = v.me.clone();
        k.connect_key_pressed(move |_, key, _, m| me.upgrade().is_some_and(|v| pressed(&v, key, m)).into());
        w.add_controller(k);
    }
    let f = gtk::EventControllerFocus::new();
    let me = v.me.clone();
    f.connect_enter(move |_| {
        if let Some(v) = me.upgrade() {
            begin_here(&v);
        }
    });
    t.bar.add_controller(f);
    let me = v.me.clone();
    t.buffer.connect_changed(move |_| {
        if let Some(v) = me.upgrade() {
            if !v.typing.quiet.get() {
                v.typing.pointed.set(None);
                v.typing.chose.set(false);
                update(&v);
            }
        }
    });
    let me = v.me.clone();
    t.buffer.connect_cursor_position_notify(move |_| {
        if let Some(v) = me.upgrade() {
            if !v.typing.quiet.get() && v.typing.state.borrow().is_some() {
                hints(&v);
            }
        }
    });
    let me = v.me.clone();
    t.list.connect_row_activated(move |_, r| {
        if let Some(v) = me.upgrade() {
            take(&v, r.index());
        }
    });
    row
}

/// Where the box for the text is: over its cell, and wider and higher when the text needs it.
fn cell_box(v: &SheetView) -> gdk::Rectangle {
    let away = gdk::Rectangle::new(-4000, 0, 100, 24);
    let st = v.typing.state.borrow();
    let Some(s) = &*st else { return away };
    let e = v.ed.borrow();
    if e.wb.current != s.sheet {
        return away;
    }
    let p = v.part();
    let a = e.area(s.at.0, s.at.1);
    let b = p.rect(&v.grid(), e.sheet(), a.r1, a.c1, a.r2, a.c2);
    let (hw, hh) = p.head();
    if b.0 + b.2 < hw || b.1 + b.3 < hh || b.0 > p.w || b.1 > p.h {
        return away;
    }
    let f = e.sheet().fmt_of(s.at.0, s.at.1);
    let t = v.typing.text();
    let room = (p.w - b.0 - 4.0).max(80.0);
    let need = voffice_draw::sheet::measure(&t, &f, Some(1e5)).0 * p.zoom + 18.0;
    let w = need.max(b.2 + 1.0).min(room);
    let h = (voffice_draw::sheet::measure(&t, &f, Some(((w - 8.0) / p.zoom).max(10.0))).1 * p.zoom + 6.0).max(b.3 + 1.0).min((p.h - b.1).max(b.3 + 1.0));
    gdk::Rectangle::new(b.0 as i32, b.1 as i32, w.ceil() as i32, h.ceil() as i32)
}

pub fn place(v: &SheetView) {
    if v.typing.state.borrow().is_some() {
        style(v);
        v.overlay.queue_allocate();
    }
}

/// The text in the box looks as it will look in the cell.
fn style(v: &SheetView) {
    let e = v.ed.borrow();
    let Some((_, r, c)) = at(v) else { return };
    let f = e.sheet().drawn(e.sheet().fmt_of(r, c));
    let look = documents_core::cell_look::look(f.look);
    // The name goes into a style sheet, so only plain letters of it.
    let font: String = look.as_ref().and_then(|l| l.font_name()).unwrap_or("Calibri").chars().filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-')).collect();
    let px = documents_core::sheet_grid::font_px(&f) * v.part().zoom;
    let families: Vec<String> = voffice_draw::fonts::family_list(Some(&font)).split(',').map(str::trim).map(|f| if f.ends_with("serif") && !f.contains(' ') || f == "monospace" { f.to_string() } else { format!("\"{f}\"") }).collect();
    let families = families.join(", ");
    let t = &v.typing;
    t.css.load_from_string(&format!(
        ".{} {{ font-family: {families}; font-size: {px:.1}px; font-weight: {}; font-style: {}; }}",
        t.class,
        if f.bold { 700 } else { 400 },
        if f.italic { "italic" } else { "normal" }
    ));
}

/// The cell that is being typed: (sheet, row, column).
pub fn at(v: &SheetView) -> Option<(usize, u32, u32)> {
    v.typing.state.borrow().as_ref().map(|s| (s.sheet, s.at.0, s.at.1))
}

/// Whether a formula is being typed now.
pub fn formula_open(v: &SheetView) -> bool {
    at(v).is_some() && v.typing.text().starts_with('=')
}

/// The cells of the formula's references that are on this sheet, each with its colour.
pub fn marks(v: &SheetView) -> Vec<(Range, u32)> {
    let Some((home, ..)) = at(v) else { return Vec::new() };
    let e = v.ed.borrow();
    let names = e.wb.names();
    help::references(&v.typing.text())
        .into_iter()
        .enumerate()
        .filter(|(_, r)| {
            let i = r.sheet.as_ref().map_or(Some(home), |n| names.iter().position(|x| x.eq_ignore_ascii_case(n)));
            i == Some(e.wb.current)
        })
        .map(|(k, r)| (Range { r1: r.cells[0], c1: r.cells[1], r2: r.cells[2], c2: r.cells[3] }, REF_INKS[k % REF_INKS.len()]))
        .collect()
}

/// Starts to type in the active cell. `first` replaces the text; None keeps it.
pub fn begin(v: &SheetView, first: Option<&str>, fresh: bool) {
    if v.typing.state.borrow().is_some() || !open(v, fresh) {
        return;
    }
    let t = &v.typing;
    if let Some(f) = first {
        t.set_text(f);
    }
    t.buffer.place_cursor(&t.buffer.end_iter());
    t.cell.set_visible(true);
    update(v);
    t.cell.grab_focus();
}

/// Starts to type in the formula bar, which already has the keyboard.
fn begin_here(v: &SheetView) {
    if v.typing.state.borrow().is_none() {
        if open(v, false) {
            v.typing.cell.set_visible(true);
            update(v);
        } else {
            v.canvas.grab_focus();
        }
    }
}

fn open(v: &SheetView, fresh: bool) -> bool {
    v.object.set(None);
    let e = v.ed.borrow();
    let (r, c) = e.active;
    if e.locked(Range::cell(r, c)) {
        drop(e);
        v.host.say("This sheet is protected. Turn that off in the Sheet menu to change it.");
        return false;
    }
    let old = e.editable(r, c);
    let sheet = e.wb.current;
    drop(e);
    v.reveal(r, c);
    v.typing.set_text(&old);
    v.typing.state.replace(Some(State { sheet, at: (r, c), fresh, old }));
    v.typing.ends.set_visible(true);
    style(v);
    true
}

/// Shows the text in both places again, with the colours of its references.
fn update(v: &SheetView) {
    let t = &v.typing;
    if t.state.borrow().is_none() {
        return;
    }
    let text = t.text();
    let (a, b) = (t.buffer.start_iter(), t.buffer.end_iter());
    t.buffer.remove_all_tags(&a, &b);
    let chars = |byte: usize| text[..byte].chars().count() as i32;
    for (k, r) in help::references(&text).into_iter().enumerate() {
        t.buffer.apply_tag_by_name(&format!("ref{}", k % REF_INKS.len()), &t.buffer.iter_at_offset(chars(r.from)), &t.buffer.iter_at_offset(chars(r.to)));
    }
    hints(v);
    v.overlay.queue_allocate();
    v.canvas.queue_draw();
}

fn hints(v: &SheetView) {
    let t = &v.typing;
    let text = t.text();
    let cur = text.chars().take(t.cursor() as usize).map(|c| c.len_utf16() as u32).sum();
    let s = help::suggestions(&text, cur, 7);
    let names: Vec<String> = s.as_ref().map(|s| s.items.iter().map(|i| i.name.clone()).collect()).unwrap_or_default();
    if *t.names.borrow() != names {
        t.list.remove_all();
        for f in s.iter().flat_map(|s| &s.items) {
            let b = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            let n = gtk::Label::builder().label(&f.name).xalign(0.0).build();
            n.add_css_class("function-name");
            let w = gtk::Label::builder().label(&f.summary).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).max_width_chars(48).build();
            w.add_css_class("words");
            b.append(&n);
            b.append(&w);
            t.list.append(&b);
        }
        t.list.select_row(t.list.row_at_index(0).as_ref());
        t.names.replace(names);
        t.chose.set(false);
    }
    let any = !t.names.borrow().is_empty();
    t.list.set_visible(any);
    let tip = help::call_tip(&text, cur);
    t.tip.set_visible(tip.is_some());
    if let Some(c) = &tip {
        t.tip.set_markup(&tip_words(&c.function.syntax, c.argument));
    }
    t.hint.set_visible(any || tip.is_some());
    v.overlay.queue_allocate();
}

/// "SUM(number1, [number2], …)" with the argument at the cursor in bold.
fn tip_words(syntax: &str, arg: u32) -> String {
    let esc = |s: &str| glib::markup_escape_text(s).to_string();
    let Some((name, rest)) = syntax.split_once('(') else { return esc(syntax) };
    let inner = rest.trim_end_matches(')');
    let parts: Vec<&str> = inner.split(',').collect();
    // The last argument of many functions repeats.
    let at = (arg as usize).min(parts.len().saturating_sub(1));
    let l: Vec<String> = parts.iter().enumerate().map(|(i, p)| if i == at { format!("<b>{}</b>", esc(p)) } else { esc(p) }).collect();
    format!("{}({})", esc(name), l.join(","))
}

/// Puts a function from the list into the formula.
fn take(v: &SheetView, k: i32) {
    let t = &v.typing;
    let Some(name) = t.names.borrow().get(k.max(0) as usize).cloned() else { return };
    let text = t.text();
    let cur: u32 = text.chars().take(t.cursor() as usize).map(|c| c.len_utf16() as u32).sum();
    let Some(s) = help::suggestions(&text, cur, 1) else { return };
    let mut units = 0;
    let from = text.chars().take_while(|c| { units += c.len_utf16() as u32; units <= s.start }).count() as i32;
    replace(v, from, t.cursor(), &format!("{name}("));
}

fn replace(v: &SheetView, from: i32, to: i32, with: &str) {
    let b = &v.typing.buffer;
    v.typing.quiet.set(true);
    let (mut x, mut y) = (b.iter_at_offset(from), b.iter_at_offset(to));
    b.begin_user_action();
    b.delete(&mut x, &mut y);
    b.insert(&mut x, with);
    b.end_user_action();
    b.place_cursor(&b.iter_at_offset(from + with.chars().count() as i32));
    v.typing.quiet.set(false);
    update(v);
}

/// Adds a function from the page of functions: at the cursor of a formula, or as a new formula.
pub fn add_function(v: &SheetView, name: &str) {
    if at(v).is_none() {
        begin(v, Some("="), false);
    }
    if at(v).is_some() {
        if !v.typing.text().starts_with('=') {
            v.typing.set_text("=");
            v.typing.buffer.place_cursor(&v.typing.buffer.end_iter());
        }
        let c = v.typing.cursor();
        replace(v, c, c, &format!("{name}("));
        v.typing.cell.grab_focus();
    }
}

/// Starts a formula that is ready to change, as the sum button does.
pub fn propose(v: &SheetView, at: (u32, u32), text: &str) {
    v.select(at, at);
    begin(v, Some(text), false);
    if text.ends_with("()") {
        let b = &v.typing.buffer;
        b.place_cursor(&b.iter_at_offset(b.char_count() - 1));
    }
}

// ---------------------------------------------------------------- references with the mouse and the arrows

/// Whether a click on a cell gives a reference now.
pub fn points(v: &SheetView) -> bool {
    if at(v).is_none() {
        return false;
    }
    let t = &v.typing;
    let text = t.text();
    t.pointed.get().is_some_and(|p| p.to == t.cursor()) || help::takes_ref(&text, t.cursor_byte(&text))
}

pub fn point(v: &SheetView, a: (u32, u32), b: (u32, u32)) {
    let t = &v.typing;
    let Some((home, ..)) = at(v) else { return };
    let name = {
        let e = v.ed.borrow();
        let (x, y) = (e.area(a.0, a.1), e.area(b.0, b.1));
        let one = x == y;
        let g = if one { Range::cell(x.r1, x.c1) } else { Range { r1: x.r1.min(y.r1), c1: x.c1.min(y.c1), r2: x.r2.max(y.r2), c2: x.c2.max(y.c2) } };
        if e.wb.current == home { g.name() } else { format!("{}!{}", refs::sheet_ref_name(&e.sheet().name), g.name()) }
    };
    let (from, to) = t.pointed.get().map_or((t.cursor(), t.cursor()), |p| (p.from, p.to));
    replace(v, from, to, &name);
    t.pointed.set(Some(Pointed { from, to: from + name.chars().count() as i32, a, b }));
}

// ---------------------------------------------------------------- the end of an entry

/// Ends the typing and keeps the text. False when the cell does not take it; then the typing goes on.
pub fn end(v: &SheetView) -> bool {
    finish(v, false)
}

fn finish(v: &SheetView, all: bool) -> bool {
    let t = &v.typing;
    let Some((sheet, r, c)) = at(v) else { return true };
    let text = help::closed(&t.text());
    let same = t.state.borrow().as_ref().is_some_and(|s| s.old == text);
    if !same {
        let no = {
            let e = v.ed.borrow();
            if e.wb.current == sheet { e.refused(r, c, &text) } else { None }
        };
        if let Some(why) = no {
            let w = v.canvas.clone();
            let cell = t.cell.clone();
            glib::spawn_future_local(async move {
                ui::tell(&w, "The cell does not take this", &why).await;
                cell.grab_focus();
            });
            return false;
        }
    }
    close(v);
    back(v, sheet, (r, c));
    if !same || all {
        let g = {
            let e = v.ed.borrow();
            if all { e.used() } else { Range::cell(r, c) }
        };
        v.edit(|e| e.enter(&text, g));
    }
    true
}

/// The cell keeps the text that it had before.
pub fn cancel(v: &SheetView) {
    if let Some((s, r, c)) = at(v) {
        close(v);
        back(v, s, (r, c));
        v.sync();
    }
}

/// A formula can point to other sheets; its own sheet shows again at the end.
fn back(v: &SheetView, sheet: usize, at: (u32, u32)) {
    if v.ed.borrow().wb.current != sheet {
        v.show_sheet(sheet);
        v.ed.borrow_mut().select(at, at);
    }
}

/// Keeps the text when the cell takes it, and drops it otherwise. For a save or an undo, which cannot wait.
pub fn keep(v: &SheetView) {
    if at(v).is_some() && !end(v) {
        cancel(v);
    }
}

fn close(v: &SheetView) {
    let t = &v.typing;
    t.state.replace(None);
    t.pointed.set(None);
    t.hint.set_visible(false);
    t.ends.set_visible(false);
    let had = t.cell.has_focus() || t.bar.has_focus();
    t.cell.set_visible(false);
    if had {
        v.canvas.grab_focus();
    }
}

/// Shows the active cell in the formula bar while nobody types.
pub fn sync(v: &SheetView) {
    let t = &v.typing;
    let (name, text) = {
        let e = v.ed.borrow();
        let g = e.range();
        let (r, c) = e.active;
        let name = if g.one() || g == e.area(r, c) { refs::ref_name(r, c) } else if g.whole_cols() || g.whole_rows() { g.name() } else { refs::ref_name(r, c) };
        (name, e.editable(r, c))
    };
    if !t.name.has_focus() && t.name.delegate().is_none_or(|d| !d.has_focus()) && t.name.text() != name {
        t.name.set_text(&name);
    }
    if t.state.borrow().is_none() && t.text() != text {
        t.set_text(&text);
    }
}

fn pressed(v: &Rc<SheetView>, key: gdk::Key, m: gdk::ModifierType) -> bool {
    let t = &v.typing;
    if t.state.borrow().is_none() {
        return false;
    }
    let shift = m.contains(gdk::ModifierType::SHIFT_MASK);
    let ctrl = m.contains(gdk::ModifierType::CONTROL_MASK);
    let alt = m.contains(gdk::ModifierType::ALT_MASK);
    let fresh = t.state.borrow().as_ref().is_some_and(|s| s.fresh);
    let listed = t.hint.is_visible() && t.list.is_visible();
    use gdk::Key as K;
    let leave = |dr: i32, dc: i32| {
        if end(v) {
            v.after_entry(dr, dc);
        }
        true
    };
    match key {
        K::Escape => cancel(v),
        K::Return | K::KP_Enter | K::ISO_Enter => {
            if alt {
                t.buffer.insert_at_cursor("\n");
            } else if ctrl {
                finish(v, true);
            } else if listed && t.chose.get() {
                take(v, t.list.selected_row().map_or(0, |r| r.index()));
            } else {
                return leave(if shift { -1 } else { 1 }, 0);
            }
        }
        K::Tab | K::KP_Tab | K::ISO_Left_Tab => {
            if listed && !shift {
                take(v, t.list.selected_row().map_or(0, |r| r.index()));
            } else {
                return leave(0, if shift || key == K::ISO_Left_Tab { -1 } else { 1 });
            }
        }
        K::Up | K::Down if listed && !ctrl => {
            let n = t.names.borrow().len() as i32;
            let k = t.list.selected_row().map_or(0, |r| r.index()) + if key == K::Down { 1 } else { -1 };
            t.list.select_row(t.list.row_at_index(k.rem_euclid(n.max(1))).as_ref());
            t.chose.set(true);
        }
        K::Up | K::Down | K::Left | K::Right if points(v) && !alt => {
            let (dr, dc) = match key { K::Up => (-1, 0), K::Down => (1, 0), K::Left => (0, -1), _ => (0, 1) };
            let start = {
                let e = v.ed.borrow();
                let home = t.state.borrow().as_ref().map_or((0, 0), |s| s.at);
                let (a, b) = t.pointed.get().map_or((home, home), |p| (p.a, p.b));
                let b = e.step(b, dr, dc, ctrl);
                (if shift { a } else { b }, b)
            };
            point(v, start.0, start.1);
            v.reveal(start.1 .0, start.1 .1);
        }
        K::Up | K::Down | K::Left | K::Right if fresh && !alt && !shift && !ctrl => {
            let (dr, dc) = match key { K::Up => (-1, 0), K::Down => (1, 0), K::Left => (0, -1), _ => (0, 1) };
            v.tab_from.set(None);
            return leave(dr, dc);
        }
        K::Page_Down | K::Page_Up if ctrl && formula_open(v) => v.next_sheet(if key == K::Page_Down { 1 } else { -1 }),
        K::F2 => {
            if let Some(s) = &mut *t.state.borrow_mut() {
                s.fresh = !s.fresh;
            }
        }
        K::F4 => {
            let text = t.text();
            if let Some((new, at)) = help::relock(&text, t.cursor_byte(&text)) {
                t.set_text(&new);
                t.buffer.place_cursor(&t.buffer.iter_at_offset(new[..at].chars().count() as i32));
                update(v);
            }
        }
        _ => return false,
    }
    true
}

/// Adds the Σ formula: at once under a selected block, or as a proposal in an empty cell.
pub fn sum(v: &SheetView, name: &str) {
    if !end(v) {
        return;
    }
    let made = v.ed.borrow().auto_sum(name);
    let block = !v.ed.borrow().range().one();
    let Some((at, f)) = made else { return };
    if block {
        // Every column of the block gets its own total.
        let g = v.ed.borrow().used();
        let down = at.0 > g.r2;
        let to = if down { Range { r1: at.0, c1: g.c1, r2: at.0, c2: g.c2 } } else { Range { r1: g.r1, c1: at.1, r2: g.r2, c2: at.1 } };
        let first = if down {
            format!("={name}({})", Range { c2: g.c1, ..g }.name())
        } else {
            f
        };
        v.edit(|e: &mut SheetEdit| {
            e.enter(&first, to);
            e.select((to.r1, to.c1), (to.r2, to.c2));
        });
    } else {
        propose(v, at, &f);
    }
}
