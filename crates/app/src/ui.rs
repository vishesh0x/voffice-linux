//! Small pieces of user interface that all windows use.

use crate::tf;
use crate::brand;
use crate::i18n::t;
use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::cell::RefCell;
use std::rc::Rc;

/// A button with an icon, a name for screen readers and a tip.
pub fn icon_button(icon: &str, tip: &str, action: &str) -> gtk::Button {
    let b = gtk::Button::builder().icon_name(icon).tooltip_text(&*t(tip)).focus_on_click(false).build();
    b.add_css_class("flat");
    if !action.is_empty() {
        b.set_detailed_action_name(action);
    }
    name(&b, tip);
    b
}

pub fn text_button(label: &str, tip: &str, action: &str) -> gtk::Button {
    let b = gtk::Button::builder().label(&*t(label)).tooltip_text(&*t(tip)).focus_on_click(false).build();
    b.add_css_class("flat");
    if !action.is_empty() {
        b.set_detailed_action_name(action);
    }
    name(&b, tip);
    b
}

/// A button that stays down while its action is on.
pub fn toggle(icon: &str, tip: &str, action: &str) -> gtk::ToggleButton {
    let b = gtk::ToggleButton::builder().icon_name(icon).tooltip_text(&*t(tip)).focus_on_click(false).build();
    b.add_css_class("flat");
    b.set_detailed_action_name(action);
    name(&b, tip);
    b
}

/// The name for screen readers. A tip can name a shortcut in brackets; the name leaves it out.
pub fn name(w: &impl IsA<gtk::Accessible>, tip: &str) {
    let plain = tip.split(" (").next().unwrap_or(tip);
    w.update_property(&[gtk::accessible::Property::Label(&t(plain))]);
}

/// A button that opens a menu. Lines are (label, action); an empty label starts a new part, and an empty action makes
/// the label the title of the next part.
pub fn menu_button(icon: &str, tip: &str, items: &[(&str, &str)]) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder().icon_name(icon).tooltip_text(&*t(tip)).menu_model(&menu(items)).focus_on_click(false).build();
    b.add_css_class("flat");
    name(&b, tip);
    b
}

pub fn menu(items: &[(&str, &str)]) -> gio::Menu {
    let m = gio::Menu::new();
    let mut part = gio::Menu::new();
    let mut title: Option<String> = None;
    for (label, action) in items {
        if action.is_empty() {
            if part.n_items() > 0 {
                m.append_section(title.as_deref(), &part);
                part = gio::Menu::new();
            }
            title = (!label.is_empty()).then(|| t(label).into_owned());
        } else {
            part.append(Some(&t(label)), Some(action));
        }
    }
    if part.n_items() > 0 {
        m.append_section(title.as_deref(), &part);
    }
    m
}

/// Runs `f` at a click, as long as `me` is there.
pub fn on_click<V: 'static>(b: &gtk::Button, me: &std::rc::Weak<V>, f: impl Fn(&Rc<V>) + 'static) {
    let me = me.clone();
    b.connect_clicked(move |_| {
        if let Some(v) = me.upgrade() {
            f(&v);
        }
    });
}

/// The row of names over the lists at the side.
pub fn switcher(stack: &gtk::Stack) -> gtk::StackSwitcher {
    let sw = gtk::StackSwitcher::builder().stack(stack).margin_top(6).margin_bottom(6).margin_start(8).margin_end(8).build();
    // Long words (German has some) must not make the whole window wider.
    let mut b = sw.first_child();
    while let Some(x) = b {
        if let Some(l) = x.first_child().and_downcast::<gtk::Label>() {
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            x.set_tooltip_text(Some(&l.label()));
        }
        x.set_hexpand(true);
        b = x.next_sibling();
    }
    sw
}

pub fn separator() -> gtk::Separator {
    gtk::Separator::new(gtk::Orientation::Vertical)
}

/// A row of tools that scrolls to the side in a narrow window.
pub fn bar(items: &[&gtk::Widget]) -> gtk::Box {
    let b = gtk::Box::new(gtk::Orientation::Horizontal, 2);
    b.add_css_class("format-bar");
    items.iter().for_each(|w| b.append(*w));
    sideways(&b, "Format")
}

/// A row that scrolls to the side when it is wider than the window. The wheel moves it too, and a small arrow
/// shows at each end that has more, so no tool looks cut off.
pub fn sideways(row: &gtk::Box, name: &str) -> gtk::Box {
    let s = gtk::ScrolledWindow::builder().child(row).vscrollbar_policy(gtk::PolicyType::Never).hscrollbar_policy(gtk::PolicyType::External).hexpand(true).build();
    s.add_css_class("undershoot-start");
    s.add_css_class("undershoot-end");
    let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
    let at = s.hadjustment();
    wheel.connect_scroll(move |_, _, dy| {
        if at.upper() <= at.page_size() {
            return glib::Propagation::Proceed;
        }
        at.set_value(at.value() + dy * 60.0);
        glib::Propagation::Stop
    });
    s.add_controller(wheel);
    s.update_property(&[gtk::accessible::Property::Label(&t(name))]);
    let line = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    let end = |icon: &str, tip: &str, way: f64| {
        let b = icon_button(icon, tip, "");
        b.set_visible(false);
        b.set_focusable(false);
        b.add_css_class("more-tools");
        b.set_valign(gtk::Align::Center);
        let s = s.clone();
        b.connect_clicked(move |_| {
            let a = s.hadjustment();
            let to = (a.value() + way * (a.page_size() - 60.0).max(60.0)).clamp(0.0, (a.upper() - a.page_size()).max(0.0));
            let target = adw::CallbackAnimationTarget::new(move |v| a.set_value(v));
            adw::TimedAnimation::builder().widget(&s).value_from(s.hadjustment().value()).value_to(to).duration(180).easing(adw::Easing::EaseOutCubic).target(&target).build().play();
        });
        b
    };
    let (back, on) = (end("go-previous-symbolic", "Tools on the left", -1.0), end("go-next-symbolic", "More tools", 1.0));
    line.append(&back);
    line.append(&s);
    line.append(&on);
    // The size changes while GTK gives out the space, so the arrows wait until that is over.
    let wait = std::rc::Rc::new(std::cell::Cell::new(false));
    let (b1, b2) = (back.downgrade(), on.downgrade());
    let look = move |a: &gtk::Adjustment| {
        if wait.replace(true) {
            return;
        }
        let (a, wait, b1, b2) = (a.clone(), wait.clone(), b1.clone(), b2.clone());
        glib::idle_add_local_once(move || {
            wait.set(false);
            if let (Some(b1), Some(b2)) = (b1.upgrade(), b2.upgrade()) {
                b1.set_visible(a.value() > a.lower() + 1.0);
                b2.set_visible(a.value() + a.page_size() < a.upper() - 1.0);
            }
        });
    };
    s.hadjustment().connect_changed(look.clone());
    s.hadjustment().connect_value_changed(look);
    line
}

const SWATCHES: [u32; 30] = [
    0x000000, 0x434343, 0x7F7F7F, 0xB7B7B7, 0xFFFFFF, 0x980000, 0xC4421A, 0xFF0000, 0xFF9900, 0xFFC000, 0xFFFF00, 0x92D050, 0x00B050, 0x2B7148, 0x00B0F0, 0x0070C0,
    0x2B5BA6, 0x002060, 0x7030A0, 0xC27BA0, 0xF4CCCC, 0xFCE5CD, 0xFFF2CC, 0xD9EAD3, 0xD0E0E3, 0xC9DAF8, 0xD9D2E9, 0xEAD1DC, 0xE7E3DA, 0x5C5850,
];

fn color_name(c: u32) -> String {
    const NAMES: [(u32, &str); 12] = [
        (0x000000, "Black"), (0xFFFFFF, "White"), (0x7F7F7F, "Grey"), (0xFF0000, "Red"), (0xFF9900, "Orange"), (0xFFFF00, "Yellow"),
        (0x00B050, "Green"), (0x00B0F0, "Light blue"), (0x0070C0, "Blue"), (0x002060, "Dark blue"), (0x7030A0, "Purple"), (0xC4421A, "Vermilion"),
    ];
    NAMES.iter().find(|n| n.0 == c).map_or_else(|| tf!("Colour {c}", c = format!("{:06X}", c)), |n| t(n.1).into_owned())
}

/// A button that opens a page of colours. `none` names the choice for no colour. `pick` gets RGB, or None.
pub fn color_button(icon: &str, tip: &str, none: Option<&str>, pick: impl Fn(Option<u32>) + 'static) -> gtk::MenuButton {
    let pick = Rc::new(pick);
    let pop = gtk::Popover::new();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let grid = gtk::Grid::builder().row_spacing(4).column_spacing(4).build();
    for (i, c) in SWATCHES.iter().enumerate() {
        let b = gtk::Button::builder().tooltip_text(color_name(*c)).build();
        name(&b, &color_name(*c));
        b.add_css_class("swatch");
        let area = gtk::DrawingArea::builder().content_width(22).content_height(22).accessible_role(gtk::AccessibleRole::Presentation).build();
        let k = brand::rgba(0xFF00_0000 | c);
        area.set_draw_func(move |_, cr, _, _| {
            cr.set_source_rgb(k.red().into(), k.green().into(), k.blue().into());
            let _ = cr.paint();
        });
        b.set_child(Some(&area));
        let (p, pop, c) = (pick.clone(), pop.clone(), *c);
        b.connect_clicked(move |_| {
            pop.popdown();
            p(Some(c));
        });
        grid.attach(&b, (i % 10) as i32, (i / 10) as i32, 1, 1);
    }
    if let Some(n) = none {
        let b = gtk::Button::with_label(&t(n));
        b.add_css_class("flat");
        let (p, pop) = (pick.clone(), pop.clone());
        b.connect_clicked(move |_| {
            pop.popdown();
            p(None);
        });
        col.append(&b);
    }
    col.append(&grid);
    let more = gtk::Button::with_label(&t("More colours…"));
    more.add_css_class("flat");
    let (p, pop2) = (pick.clone(), pop.clone());
    more.connect_clicked(move |b| {
        pop2.popdown();
        let win = b.root().and_downcast::<gtk::Window>();
        let p = p.clone();
        glib::spawn_future_local(async move {
            if let Ok(c) = gtk::ColorDialog::builder().with_alpha(false).build().choose_rgba_future(win.as_ref(), None).await {
                let f = |v: f32| (v * 255.0).round() as u32;
                p(Some(f(c.red()) << 16 | f(c.green()) << 8 | f(c.blue())));
            }
        });
    });
    col.append(&more);
    pop.set_child(Some(&col));
    let b = gtk::MenuButton::builder().icon_name(icon).tooltip_text(&*t(tip)).popover(&pop).focus_on_click(false).build();
    b.add_css_class("flat");
    name(&b, tip);
    b
}

/// Asks for one or more texts. `fields` are (label, first value). None when the user cancels.
pub async fn ask(parent: &impl IsA<gtk::Widget>, title: &str, body: &str, fields: &[(&str, &str)], ok: &str) -> Option<Vec<String>> {
    let d = adw::AlertDialog::builder().heading(&*t(title)).body(&*t(body)).default_response("ok").close_response("cancel").build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t(ok))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let rows: Vec<adw::EntryRow> = fields
        .iter()
        .map(|(label, v)| {
            let r = adw::EntryRow::builder().title(&*t(label)).text(*v).activates_default(true).build();
            list.append(&r);
            r
        })
        .collect();
    d.set_extra_child(Some(&list));
    if let Some(r) = rows.first() {
        d.set_focus(Some(r));
    }
    let r = d.choose_future(Some(parent)).await;
    (r == "ok").then(|| rows.iter().map(|r| r.text().to_string()).collect())
}

/// Asks for a longer text.
pub async fn ask_words(parent: &impl IsA<gtk::Widget>, title: &str, first: &str, ok: &str) -> Option<String> {
    let d = adw::AlertDialog::builder().heading(&*t(title)).close_response("cancel").build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t(ok))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let area = gtk::TextView::builder().wrap_mode(gtk::WrapMode::WordChar).top_margin(8).bottom_margin(8).left_margin(8).right_margin(8).accepts_tab(false).build();
    name(&area, title);
    area.buffer().set_text(first);
    let s = gtk::ScrolledWindow::builder().child(&area).min_content_height(110).build();
    s.add_css_class("card");
    d.set_extra_child(Some(&s));
    d.set_focus(Some(&area));
    let r = d.choose_future(Some(parent)).await;
    let b = area.buffer();
    (r == "ok").then(|| b.text(&b.start_iter(), &b.end_iter(), false).to_string())
}

/// A question with buttons: (id, label, how it looks). The answer is the id; "cancel" when the user closes it.
pub async fn choose(parent: &impl IsA<gtk::Widget>, title: &str, body: &str, answers: &[(&str, &str, adw::ResponseAppearance)]) -> String {
    let d = adw::AlertDialog::builder().heading(&*t(title)).body(&*t(body)).close_response("cancel").build();
    for (id, label, look) in answers {
        d.add_response(id, &t(label));
        d.set_response_appearance(id, *look);
        if *look == adw::ResponseAppearance::Suggested {
            d.set_default_response(Some(id));
        }
    }
    d.choose_future(Some(parent)).await.to_string()
}

pub async fn tell(parent: &impl IsA<gtk::Widget>, title: &str, body: &str) {
    choose(parent, title, body, &[("cancel", "OK", adw::ResponseAppearance::Default)]).await;
}

/// Closes a dialog that the program itself opened. A dialog that is still on its way in does not close, so this tries again.
pub fn shut(d: &impl IsA<adw::Dialog>) {
    let d = d.clone().upcast::<adw::Dialog>();
    d.force_close();
    let left = std::cell::Cell::new(100);
    glib::timeout_add_local(std::time::Duration::from_millis(30), move || {
        if d.parent().is_none() || left.replace(left.get() - 1) == 0 {
            return glib::ControlFlow::Break;
        }
        d.force_close();
        glib::ControlFlow::Continue
    });
}

/// Adds an action that runs `f`.
pub fn action(g: &impl IsA<gio::ActionMap>, name: &str, f: impl Fn() + 'static) -> gio::SimpleAction {
    let a = gio::SimpleAction::new(name, None);
    a.connect_activate(move |_, _| f());
    g.add_action(&a);
    a
}

/// Adds an action with a text parameter.
pub fn action_with(g: &impl IsA<gio::ActionMap>, name: &str, f: impl Fn(&str) + 'static) -> gio::SimpleAction {
    let a = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
    a.connect_activate(move |_, v| f(v.and_then(|v| v.str()).unwrap_or("")));
    g.add_action(&a);
    a
}

/// Adds an action that is on or off; the state follows `set_on`.
pub fn switch(g: &impl IsA<gio::ActionMap>, name: &str, on: bool, f: impl Fn() + 'static) -> gio::SimpleAction {
    let a = gio::SimpleAction::new_stateful(name, None, &on.to_variant());
    a.connect_activate(move |_, _| f());
    g.add_action(&a);
    a
}

pub fn set_on(g: &gio::SimpleActionGroup, name: &str, on: bool) {
    if let Some(a) = g.lookup_action(name).and_downcast::<gio::SimpleAction>() {
        let v = on.to_variant();
        if a.state().as_ref() != Some(&v) {
            a.set_state(&v);
        }
    }
}

/// The value of a choice action (one of several, like the alignment).
pub fn set_choice(g: &gio::SimpleActionGroup, name: &str, v: &str) {
    if let Some(a) = g.lookup_action(name).and_downcast::<gio::SimpleAction>() {
        let v = v.to_variant();
        if a.state().as_ref() != Some(&v) {
            a.set_state(&v);
        }
    }
}

pub fn choice(g: &impl IsA<gio::ActionMap>, name: &str, first: &str, f: impl Fn(&str) + 'static) -> gio::SimpleAction {
    let a = gio::SimpleAction::new_stateful(name, Some(glib::VariantTy::STRING), &first.to_variant());
    a.connect_activate(move |_, v| f(v.and_then(|v| v.str()).unwrap_or("")));
    g.add_action(&a);
    a
}

pub fn enable(g: &gio::SimpleActionGroup, name: &str, on: bool) {
    if let Some(a) = g.lookup_action(name).and_downcast::<gio::SimpleAction>() {
        if a.is_enabled() != on {
            a.set_enabled(on);
        }
    }
}

/// Shortcuts that work while a widget has the keyboard, so that the same keys still edit text in entries.
pub fn keys(w: &impl IsA<gtk::Widget>, list: &[(&str, &str)]) {
    let c = gtk::ShortcutController::new();
    for (key, action) in list {
        let (action, target) = match action.split_once("::") {
            Some((a, t)) => (a, Some(t.to_variant())),
            None => (*action, None),
        };
        let s = gtk::Shortcut::new(gtk::ShortcutTrigger::parse_string(key), Some(gtk::NamedAction::new(action)));
        s.set_arguments(target.as_ref());
        c.add_shortcut(s);
    }
    w.add_controller(c);
}

/// A menu at a point of a widget.
pub fn context_menu(w: &impl IsA<gtk::Widget>, x: f64, y: f64, m: &gio::Menu) {
    let p = gtk::PopoverMenu::from_model(Some(m));
    p.set_has_arrow(false);
    p.set_halign(gtk::Align::Start);
    pop_at(w, x, y, &p);
}

/// Shows a popover at a point of a widget, and takes it away when it closes.
pub fn pop_at(w: &impl IsA<gtk::Widget>, x: f64, y: f64, p: &(impl IsA<gtk::Popover> + IsA<gtk::Widget>)) {
    p.set_parent(w);
    p.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
    p.connect_closed(|p| {
        let p = p.clone();
        glib::idle_add_local_once(move || p.unparent());
    });
    p.popup();
}

/// Draws the wavy line under a wrong word; `step` is the height of a wave.
pub fn wave(snap: &gtk::Snapshot, x: f64, y: f64, width: f64, step: f64) {
    wave_on(&snap.append_cairo(&gtk::graphene::Rect::new((x - 1.0) as f32, (y - step) as f32, (width + 2.0) as f32, (step * 3.0) as f32)), x, y, width, step);
}

pub fn wave_on(cr: &gtk::cairo::Context, x: f64, y: f64, width: f64, step: f64) {
    let _ = cr.save();
    // This red is on the paper, which is white in the dark look too. A mark in the accent colour would read as a selection.
    cr.set_source_rgb(0.84, 0.05, 0.12);
    cr.set_line_width((step * 0.55).max(1.0));
    cr.rectangle(x, y - step, width, step * 3.0);
    cr.clip();
    cr.move_to(x, y + step * 0.5);
    let (mut at, mut up) = (x, true);
    while at < x + width {
        let to = if up { y - step * 0.35 } else { y + step * 1.35 };
        cr.curve_to(at + step * 0.6, to, at + step * 0.9, to, at + step * 1.5, y + step * 0.5);
        at += step * 1.5;
        up = !up;
    }
    let _ = cr.stroke();
    let _ = cr.restore();
}

/// Runs a function once, a short time after the last call.
#[derive(Clone, Default)]
pub struct Later(Rc<RefCell<Option<glib::SourceId>>>);

impl Later {
    pub fn run(&self, ms: u64, f: impl FnOnce() + 'static) {
        self.stop();
        let me = self.0.clone();
        let id = glib::timeout_add_local_once(std::time::Duration::from_millis(ms), move || {
            me.borrow_mut().take();
            f();
        });
        self.0.replace(Some(id));
    }

    /// As `run`, but a timer that runs goes on: work that never stops cannot put the call off.
    pub fn keep(&self, ms: u64, f: impl FnOnce() + 'static) {
        if self.0.borrow().is_none() {
            self.run(ms, f);
        }
    }

    pub fn stop(&self) {
        if let Some(id) = self.0.borrow_mut().take() {
            id.remove();
        }
    }
}

pub fn filter(name: &str, exts: &[&str]) -> gtk::FileFilter {
    let f = gtk::FileFilter::new();
    f.set_name(Some(&t(name)));
    exts.iter().for_each(|e| f.add_suffix(e));
    f
}

pub fn filters(list: &[(&str, &[&str])]) -> gio::ListStore {
    let l = gio::ListStore::new::<gtk::FileFilter>();
    list.iter().for_each(|(n, e)| l.append(&filter(n, e)));
    l
}

pub const PICTURES: &[&str] = &["png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff"];

/// Lets the user pick a picture, and reads it.
pub async fn pick_picture(win: Option<gtk::Window>) -> Option<Vec<u8>> {
    let d = gtk::FileDialog::builder().title(&*t("Pick a picture")).filters(&filters(&[("Pictures", PICTURES)])).build();
    let f = d.open_future(win.as_ref()).await.ok()?;
    let path = f.path()?;
    gio::spawn_blocking(move || std::fs::read(path)).await.ok()?.ok()
}

/// A picture in a form that every office program can show: PNG or JPEG, not too large.
pub fn office_picture(bytes: Vec<u8>) -> Option<Vec<u8>> {
    let kind = documents_core::office_logic::picture_type(&bytes);
    let (w, h) = documents_core::office_logic::picture_size(&bytes).unwrap_or((0, 0));
    if matches!(kind, Some("png" | "jpeg")) && w.max(h) <= 4000 && bytes.len() < 12_000_000 {
        return Some(bytes);
    }
    let img = image::DynamicImage::ImageRgba8(voffice_draw::pics::decode(&bytes)?);
    let img = if img.width().max(img.height()) > 3000 { img.resize(3000, 3000, image::imageops::FilterType::Triangle) } else { img };
    let mut out = std::io::Cursor::new(Vec::new());
    img.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}

/// All font families on this computer, once.
pub fn families() -> Vec<String> {
    thread_local!(static ALL: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) });
    ALL.with(|a| {
        if a.borrow().is_empty() {
            let mut v: Vec<String> = voffice_draw::fonts::context().list_families().iter().map(|f| f.name().to_string()).collect();
            v.sort_by_key(|n| n.to_lowercase());
            v.dedup();
            a.replace(v);
        }
        a.borrow().clone()
    })
}

/// A button with the name of the font, and a list to pick another one from. Each name is written in its own font.
pub struct FontButton {
    pub root: gtk::MenuButton,
}

impl FontButton {
    pub fn new(pick: impl Fn(&str) + 'static) -> FontButton {
        let pop = gtk::Popover::new();
        let root = gtk::MenuButton::builder().label(&*t("Font")).tooltip_text(&*t("Font")).popover(&pop).focus_on_click(false).width_request(130).build();
        root.add_css_class("flat");
        name(&root, "Font");
        if let Some(l) = root.first_child().and_then(|b| b.first_child()).and_then(|b| b.first_child()).and_downcast::<gtk::Label>() {
            l.set_ellipsize(gtk::pango::EllipsizeMode::End);
            l.set_max_width_chars(16);
        }
        let pick = Rc::new(pick);
        let made = std::cell::Cell::new(false);
        // The list is made when it opens for the first time: it reads every font.
        pop.connect_show(move |pop| {
            if made.replace(true) {
                return;
            }
            let list = gtk::StringList::new(&families().iter().map(String::as_str).collect::<Vec<_>>());
            let entry = gtk::SearchEntry::builder().placeholder_text(&*t("Find a font")).build();
            let f = gtk::StringFilter::builder().ignore_case(true).match_mode(gtk::StringFilterMatchMode::Substring).expression(gtk::PropertyExpression::new(gtk::StringObject::static_type(), gtk::Expression::NONE, "string")).build();
            entry.bind_property("text", &f, "search").build();
            let model = gtk::SingleSelection::builder().model(&gtk::FilterListModel::new(Some(list), Some(f))).autoselect(true).build();
            let factory = gtk::SignalListItemFactory::new();
            factory.connect_setup(|_, i| {
                let l = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
                if let Some(i) = i.downcast_ref::<gtk::ListItem>() {
                    i.set_child(Some(&l));
                }
            });
            factory.connect_bind(|_, i| {
                let Some(i) = i.downcast_ref::<gtk::ListItem>() else { return };
                let n = i.item().and_downcast::<gtk::StringObject>().map(|s| s.string()).unwrap_or_default();
                if let Some(l) = i.child().and_downcast::<gtk::Label>() {
                    l.set_text(&n);
                    let a = gtk::pango::AttrList::new();
                    a.insert(gtk::pango::AttrString::new_family(&n));
                    l.set_attributes(Some(&a));
                }
            });
            let view = gtk::ListView::builder().model(&model).factory(&factory).single_click_activate(true).build();
            name(&view, "Fonts");
            let (p, pop2) = (pick.clone(), pop.clone());
            let choose = Rc::new(move |m: &gtk::SingleSelection| {
                if let Some(s) = m.selected_item().and_downcast::<gtk::StringObject>() {
                    pop2.popdown();
                    p(&s.string());
                }
            });
            let (c, m) = (choose.clone(), model.clone());
            view.connect_activate(move |_, i| {
                m.set_selected(i);
                c(&m);
            });
            entry.connect_activate(move |_| choose(&model));
            let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
            col.append(&entry);
            col.append(&gtk::ScrolledWindow::builder().child(&view).min_content_height(320).min_content_width(260).build());
            pop.set_child(Some(&col));
            entry.grab_focus();
        });
        FontButton { root }
    }

    pub fn show(&self, font: &str) {
        let own = if font.is_empty() { t("Several fonts") } else { font.into() };
        if self.root.label().as_deref() != Some(&*own) {
            self.root.set_label(&own);
        }
    }
}

/// A field for the text size with a list of common sizes.
pub struct SizeBox {
    pub root: gtk::Box,
    entry: gtk::Entry,
}

impl SizeBox {
    pub fn new(pick: impl Fn(f32) + 'static) -> SizeBox {
        let pick = Rc::new(pick);
        let root = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        root.add_css_class("linked");
        let entry = gtk::Entry::builder().width_chars(4).max_width_chars(4).tooltip_text(&*t("Text size in points")).input_purpose(gtk::InputPurpose::Number).build();
        name(&entry, "Text size");
        entry.add_css_class("mono");
        let p = pick.clone();
        entry.connect_activate(move |e| {
            if let Ok(s) = e.text().trim().replace(',', ".").parse::<f32>() {
                p(s);
            }
        });
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        let pop = gtk::Popover::new();
        for s in [8, 9, 10, 11, 12, 14, 16, 18, 20, 24, 28, 36, 48, 72, 96] {
            let b = gtk::Button::with_label(&s.to_string());
            b.add_css_class("flat");
            b.add_css_class("mono");
            let (p, pop) = (pick.clone(), pop.clone());
            b.connect_clicked(move |_| {
                pop.popdown();
                p(s as f32);
            });
            col.append(&b);
        }
        pop.set_child(Some(&gtk::ScrolledWindow::builder().child(&col).min_content_height(300).hscrollbar_policy(gtk::PolicyType::Never).build()));
        let more = gtk::MenuButton::builder().icon_name("pan-down-symbolic").popover(&pop).focus_on_click(false).build();
        name(&more, "Common text sizes");
        root.append(&entry);
        root.append(&more);
        SizeBox { root, entry }
    }

    pub fn show(&self, size: Option<f32>) {
        let t = size.map_or(String::new(), |s| ((s * 10.0).round() / 10.0).to_string());
        if !self.entry.has_focus() && self.entry.delegate().is_none_or(|d| !d.has_focus()) && self.entry.text() != t {
            self.entry.set_text(&t);
        }
    }
}

/// A button that asks for the size of a new table.
pub fn table_button(pick: impl Fn(usize, usize) + 'static) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder().icon_name("voffice-table-symbolic").tooltip_text(&*t("Insert table")).popover(&table_pop(pick)).focus_on_click(false).build();
    b.add_css_class("flat");
    name(&b, "Insert table");
    b
}

/// Asks for the size of a new table with a grid of boxes.
pub fn table_pop(pick: impl Fn(usize, usize) + 'static) -> gtk::Popover {
    const R: usize = 8;
    const C: usize = 8;
    let pop = gtk::Popover::new();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 6);
    let label = gtk::Label::new(Some(&t("Pick the size")));
    label.add_css_class("mono");
    let area = gtk::DrawingArea::builder().accessible_role(gtk::AccessibleRole::Grid).content_width(C as i32 * 24).content_height(R as i32 * 24).focusable(true).build();
    name(&area, "Table size. Use the arrow keys and Enter.");
    let now = Rc::new(std::cell::Cell::new((1usize, 1usize)));
    let n = now.clone();
    area.set_draw_func(move |_, cr, _, _| {
        let (r, c) = n.get();
        for i in 0..R {
            for j in 0..C {
                let on = i < r && j < c;
                let k = if on { brand::color(brand::RED) } else { brand::color(brand::RULE_STRONG) };
                cr.set_source_rgba(k.red().into(), k.green().into(), k.blue().into(), if on { 0.35 } else { 1.0 });
                cr.rectangle(j as f64 * 24.0 + 2.5, i as f64 * 24.0 + 2.5, 19.0, 19.0);
                if on {
                    let _ = cr.fill_preserve();
                    cr.set_source_rgba(k.red().into(), k.green().into(), k.blue().into(), 1.0);
                }
                cr.set_line_width(1.0);
                let _ = cr.stroke();
            }
        }
    });
    let set = {
        let (now, label, area) = (now.clone(), label.clone(), area.clone());
        Rc::new(move |r: usize, c: usize| {
            now.set((r.clamp(1, R), c.clamp(1, C)));
            let (r, c) = now.get();
            label.set_text(&format!("{c} × {r}"));
            area.queue_draw();
        })
    };
    let done = {
        let (now, pop) = (now.clone(), pop.downgrade());
        Rc::new(move || {
            if let Some(p) = pop.upgrade() {
                p.popdown();
            }
            let (r, c) = now.get();
            pick(r, c);
        })
    };
    let m = gtk::EventControllerMotion::new();
    let s = set.clone();
    m.connect_motion(move |_, x, y| s((y / 24.0) as usize + 1, (x / 24.0) as usize + 1));
    area.add_controller(m);
    let g = gtk::GestureClick::new();
    let d = done.clone();
    g.connect_released(move |_, _, _, _| d());
    area.add_controller(g);
    let k = gtk::EventControllerKey::new();
    k.connect_key_pressed(move |_, key, _, _| {
        let (r, c) = now.get();
        match key {
            gdk::Key::Left => set(r, c.max(2) - 1),
            gdk::Key::Right => set(r, c + 1),
            gdk::Key::Up => set(r.max(2) - 1, c),
            gdk::Key::Down => set(r + 1, c),
            gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::space => done(),
            _ => return glib::Propagation::Proceed,
        }
        glib::Propagation::Stop
    });
    area.add_controller(k);
    col.append(&label);
    col.append(&area);
    pop.set_child(Some(&col));
    let a = area.clone();
    pop.connect_show(move |_| {
        a.grab_focus();
    });
    pop
}

/// The commands of a view: each one gets the view, as long as the view lives.
pub struct Acts<V: 'static> {
    pub group: gio::SimpleActionGroup,
    pub me: std::rc::Weak<V>,
}

impl<V: 'static> Acts<V> {
    pub fn on(&self, id: &str, f: impl Fn(&Rc<V>) + 'static) {
        let me = self.me.clone();
        action(&self.group, id, move || {
            if let Some(v) = me.upgrade() {
                f(&v);
            }
        });
    }

    /// A command with a text, as in "ed.border::1".
    pub fn with(&self, id: &str, f: impl Fn(&Rc<V>, &str) + 'static) {
        let me = self.me.clone();
        action_with(&self.group, id, move |t| {
            if let Some(v) = me.upgrade() {
                f(&v, t);
            }
        });
    }

    pub fn switch(&self, id: &str, f: impl Fn(&Rc<V>) + 'static) {
        let me = self.me.clone();
        switch(&self.group, id, false, move || {
            if let Some(v) = me.upgrade() {
                f(&v);
            }
        });
    }

    pub fn choice(&self, id: &str, first: &str, f: impl Fn(&Rc<V>, &str) + 'static) {
        let me = self.me.clone();
        choice(&self.group, id, first, move |t| {
            if let Some(v) = me.upgrade() {
                f(&v, t);
            }
        });
    }
}

/// A callback that holds a view only weakly.
pub fn weak<V: 'static>(me: &std::rc::Weak<V>, f: impl Fn(&Rc<V>) + 'static) -> impl Fn() + 'static {
    let me = me.clone();
    move || {
        if let Some(v) = me.upgrade() {
            f(&v);
        }
    }
}

/// A button with a word that opens a menu.
pub fn word_menu(label: &str, tip: &str, items: &[(&str, &str)]) -> gtk::MenuButton {
    let b = gtk::MenuButton::builder().label(&*t(label)).tooltip_text(&*t(tip)).menu_model(&menu(items)).focus_on_click(false).build();
    b.add_css_class("flat");
    name(&b, tip);
    b
}

/// A list of texts to pick from, in the language of the person.
pub fn texts(l: &[&str]) -> gtk::StringList {
    let l: Vec<_> = l.iter().map(|x| t(x)).collect();
    gtk::StringList::new(&l.iter().map(|x| &**x).collect::<Vec<_>>())
}

/// A line of a form.
pub enum Field<'a> {
    Text(&'a str, String),
    /// (title, choices, which one)
    Pick(&'a str, Vec<String>, usize),
    Switch(&'a str, bool),
    /// (title, value, least, most, digits after the point)
    Number(&'a str, f64, f64, f64, u32),
}

/// Asks for several things at once. A choice gives its number, a switch gives "1" or "".
pub async fn form(parent: &impl IsA<gtk::Widget>, title: &str, body: &str, fields: &[Field<'_>], ok: &str) -> Option<Vec<String>> {
    let d = adw::AlertDialog::builder().heading(&*t(title)).body(&*t(body)).default_response("ok").close_response("cancel").build();
    d.add_responses(&[("cancel", &t("Cancel")), ("ok", &t(ok))]);
    d.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let mut read: Vec<Box<dyn Fn() -> String>> = Vec::new();
    for (i, f) in fields.iter().enumerate() {
        let row: gtk::Widget = match f {
            Field::Text(name, v) => {
                let r = adw::EntryRow::builder().title(&*t(name)).text(v).activates_default(true).build();
                let x = r.clone();
                read.push(Box::new(move || x.text().to_string()));
                r.upcast()
            }
            Field::Pick(name, l, at) => {
                let l: Vec<_> = l.iter().map(|x| t(x)).collect();
                let l: Vec<&str> = l.iter().map(|x| &**x).collect();
                let r = adw::ComboRow::builder().title(&*t(name)).model(&gtk::StringList::new(&l)).selected(*at as u32).build();
                let x = r.clone();
                read.push(Box::new(move || x.selected().to_string()));
                r.upcast()
            }
            Field::Switch(name, on) => {
                let r = adw::SwitchRow::builder().title(&*t(name)).active(*on).build();
                let x = r.clone();
                read.push(Box::new(move || if x.is_active() { "1".into() } else { String::new() }));
                r.upcast()
            }
            Field::Number(name, v, lo, hi, digits) => {
                let r = adw::SpinRow::with_range(*lo, *hi, 1.0);
                r.set_title(&t(name));
                r.set_digits(*digits);
                r.set_value(*v);
                let x = r.clone();
                read.push(Box::new(move || {
                    x.update();
                    x.value().to_string()
                }));
                r.upcast()
            }
        };
        list.append(&row);
        if i == 0 {
            d.set_focus(Some(&row));
        }
    }
    d.set_extra_child(Some(&list));
    let r = d.choose_future(Some(parent)).await;
    (r == "ok").then(|| read.iter().map(|f| f()).collect())
}

/// Asks for a place and writes bytes there.
pub async fn save_bytes(win: Option<gtk::Window>, name: &str, bytes: Vec<u8>, host: &crate::editor::Host) {
    let d = gtk::FileDialog::builder().title(&*t("Save")).initial_name(name.replace(".jpeg", ".jpg")).build();
    let Ok(f) = d.save_future(win.as_ref()).await else { return };
    let Some(p) = f.path() else { return };
    match voffice_files::disk::write(&p, &bytes) {
        Ok(_) => host.say(&tf!("Saved as {a}.", a = p.file_name().unwrap_or_default().to_string_lossy())),
        Err(e) => host.say(&e.to_string()),
    }
}
