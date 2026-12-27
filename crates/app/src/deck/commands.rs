//! Every command of the slides view, as actions with the prefix "ed".

use super::{dialogs, show, DeckView, Tool};
use crate::ui::{self, Acts};
use documents_core::edit::deck::DeckEdit;
use documents_core::slides::arrange::Align;
use documents_core::slides::model::{LineFmt, SLine};
use documents_core::slides::paint;
use documents_core::slides::style::{Line, DASHES};
use gtk::prelude::WidgetExt;
use std::rc::Rc;

const KEYS: [(&str, &str); 43] = [
    ("<Control>c", "ed.copy"),
    ("<Control>Insert", "ed.copy"),
    ("<Control>x", "ed.cut"),
    ("<Shift>Delete", "ed.cut"),
    ("<Control>v", "ed.paste"),
    ("<Shift>Insert", "ed.paste"),
    ("<Control><Shift>v", "ed.paste-plain"),
    ("<Control>a", "ed.select-all"),
    ("<Control>d", "ed.duplicate"),
    ("<Control>b", "ed.bold"),
    ("<Control>i", "ed.italic"),
    ("<Control>u", "ed.underline"),
    ("<Control>bracketright", "ed.bigger"),
    ("<Control>bracketleft", "ed.smaller"),
    ("<Control><Shift>8", "ed.bullets"),
    ("<Control>asterisk", "ed.bullets"),
    ("<Control><Shift>7", "ed.numbers"),
    ("<Control>ampersand", "ed.numbers"),
    ("<Control>l", "ed.align::0"),
    ("<Control>e", "ed.align::1"),
    ("<Control>r", "ed.align::2"),
    ("<Control>k", "ed.link"),
    ("<Control>m", "ed.slide-add"),
    ("<Control><Shift>d", "ed.slide-copy"),
    ("<Control>g", "ed.group"),
    ("<Control><Shift>g", "ed.ungroup"),
    ("<Control><Shift>Up", "ed.order::2"),
    ("<Control>Up", "ed.order::0"),
    ("<Control>Down", "ed.order::1"),
    ("<Control><Shift>Down", "ed.order::3"),
    ("<Alt>Right", "ed.turn::15"),
    ("<Alt>Left", "ed.turn::-15"),
    ("F5", "ed.present"),
    ("<Shift>F5", "ed.present-here"),
    ("<Control>F5", "ed.present-here"),
    ("<Alt>F5", "ed.present-notes"),
    ("<Control>Page_Down", "ed.slide-next"),
    ("<Control>Page_Up", "ed.slide-before"),
    ("<Alt>t", "ed.text-box"),
    ("<Alt>p", "ed.picture"),
    ("<Alt>n", "ed.slide-add"),
    ("<Control><Alt>a", "ed.animate"),
    ("<Control><Alt>t", "ed.transition"),
];

/// 0 left, 1 centre, 2 right: the line's own alignment, or that of its shape.
pub fn align_of(v: &DeckView, l: &SLine) -> i32 {
    if l.align >= 0 {
        return l.align;
    }
    let mut e = v.ed.borrow_mut();
    let k = e.text.map(|t| t.shape).or_else(|| {
        let id = *e.selected.first()?;
        e.shapes_of(id).first().copied()
    });
    i32::from(k.and_then(|k| e.this().shapes.get(k)).is_some_and(|s| s.center))
}

fn flip(v: &DeckView, live: u32, get: fn(&SLine) -> bool, set: fn(&mut LineFmt, bool)) {
    v.edit(|e| e.flip(live, get, set));
}

fn list(v: &DeckView, kind: i32) {
    let on = v.ed.borrow_mut().sample().is_some_and(|l| l.list == kind);
    v.edit(|e| e.format_paras(0, &LineFmt { list: Some(if on { 0 } else { kind }), ..Default::default() }));
}

/// Moves the selected paragraphs in or out by one level.
pub fn level(v: &DeckView, d: i32) {
    let now = v.ed.borrow_mut().sample().map_or(0, |l| l.level);
    let to = (now + d).clamp(0, 8);
    if to != now {
        v.edit(|e| e.format_paras(0, &LineFmt { level: Some(to), ..Default::default() }));
    }
}

fn resize(v: &DeckView, up: bool) {
    let now = v.ed.borrow_mut().sample().map_or(18.0, |l| l.size_pt);
    let step = if now < 12.0 { 1.0 } else if now < 28.0 { 2.0 } else if now < 60.0 { 4.0 } else { 8.0 };
    let to = (now + if up { step } else { -step }).clamp(4.0, 400.0);
    v.edit(|e| e.format(21, &LineFmt { size_pt: Some(to), ..Default::default() }));
}

fn line(v: &DeckView, f: impl Fn(&mut Line)) {
    v.edit(|e| {
        e.style(0, |s| {
            let mut l = s.line.clone().unwrap_or(Line { color: Some(0xFF1A_1917), width_pt: 1.0, dash: DASHES[0], head: 0, tail: 0 });
            l.color = l.color.or(Some(0xFF1A_1917));
            f(&mut l);
            s.line = Some(l);
        })
    });
}

pub fn add(v: &Rc<DeckView>) {
    ui::keys(&v.canvas, &KEYS);
    let a = Acts { group: v.actions.clone(), me: v.me.clone() };
    a.on("copy", |v| v.copy(false));
    a.on("cut", |v| v.copy(true));
    a.on("paste", |v| v.paste(false));
    a.on("paste-plain", |v| v.paste(true));
    a.on("select-all", |v| {
        v.edit(|e| if e.text.is_some() { e.select_all_text() } else { e.select_all() });
    });
    a.with("spell-fix", |v, with| {
        if let Some((line, r, _)) = v.wrong_word() {
            v.edit(|e| {
                e.set_caret((line, r.start), (line, r.end));
                e.insert(with, 0);
            });
        }
    });
    a.on("spell-learn", |v| {
        if let Some(e) = v.wrong_word().and_then(|w| crate::spelling::learn(&w.2).err()) {
            v.host.say(&e);
        }
    });
    a.on("spell-skip", |v| {
        if let Some(w) = v.wrong_word() {
            crate::spelling::skip(&w.2);
        }
    });
    a.on("delete", |v| {
        if v.ed.borrow().text.is_some() {
            v.edit(DeckEdit::stop_text);
        }
        v.edit(DeckEdit::delete_objects);
    });
    a.on("duplicate", |v| {
        if v.ed.borrow().selected.is_empty() {
            v.edit(DeckEdit::duplicate_slide);
        } else {
            v.edit(|e| {
                e.stop_text();
                e.duplicate_objects();
            });
        }
    });
    a.on("open", |v| {
        let id = v.ed.borrow().selected.first().copied();
        if let Some(id) = id {
            v.open(id, None);
        }
    });

    a.switch("bold", |v| flip(v, 0, |l| l.bold, |f, on| f.bold = Some(on)));
    a.switch("italic", |v| flip(v, 0, |l| l.italic, |f, on| f.italic = Some(on)));
    a.switch("underline", |v| flip(v, 0, |l| l.underline, |f, on| f.underline = Some(on)));
    a.on("bigger", |v| resize(v, true));
    a.on("smaller", |v| resize(v, false));
    a.switch("bullets", |v| list(v, 1));
    a.switch("numbers", |v| list(v, 2));
    a.choice("align", "0", |v, t| v.edit(|e| e.format_paras(0, &LineFmt { align: t.parse().ok(), ..Default::default() })));
    a.choice("line", "1", |v, t| v.edit(|e| e.format_paras(0, &LineFmt { spacing: t.parse().ok(), ..Default::default() })));

    a.on("text-box", |v| v.set_tool(Some(Tool::TextBox)));
    a.on("picture", |v| dialogs::picture(v, false));
    a.on("picture-replace", |v| dialogs::picture(v, true));
    a.on("picture-save", dialogs::save_picture);
    a.on("crop", dialogs::crop);
    a.with("chart", |v, t| dialogs::new_chart(v, t.parse().unwrap_or(0)));

    a.with("order", |v, t| v.edit(|e| e.order(t.parse().unwrap_or(0))));
    a.on("group", |v| v.edit(DeckEdit::group));
    a.on("ungroup", |v| v.edit(DeckEdit::ungroup));
    a.with("line-up", |v, t| {
        let how = match t { "left" => Align::Left, "center" => Align::Center, "right" => Align::Right, "top" => Align::Top, "middle" => Align::Middle, _ => Align::Bottom };
        v.edit(|e| e.align(how));
    });
    a.with("spread", |v, t| {
        if v.ed.borrow().selected.len() < 3 {
            v.host.say("Select three objects or more for this.");
            return;
        }
        v.edit(|e| e.distribute(t == "across"));
    });
    a.with("turn", |v, t| {
        let d: f32 = t.parse().unwrap_or(90.0);
        let l: Vec<(i32, f32)> = v.ed.borrow_mut().chosen().iter().map(|o| (o.id, (o.rotation + d).rem_euclid(360.0))).collect();
        v.edit(|e| {
            e.each(31, |e, i, id| {
                if let Some(x) = l.iter().find(|x| x.0 == id) {
                    e.set_rotation(i, id, x.1);
                }
            })
        });
    });
    a.with("flip", |v, t| v.edit(|e| e.each(0, |e, i, id| e.flip_object(i, id, t == "h"))));
    a.on("place", dialogs::place);
    a.with("line-width", |v, t| line(v, |l| l.width_pt = t.parse().unwrap_or(1.0)));
    a.with("dash", |v, t| line(v, |l| l.dash = DASHES[t.parse::<usize>().unwrap_or(0).min(DASHES.len() - 1)]));
    a.with("ends", |v, t| {
        v.edit(|e| {
            e.each(0, |e, i, id| {
                let (head, tail) = match t { "1" => (0, 1), "2" => (1, 1), _ => (0, 0) };
                e.set_line_ends(i, id, head, tail);
            })
        })
    });
    a.on("shadow", |v| v.edit(|e| e.style(0, |s| s.shadow = if s.shadow.is_some() { None } else { Some(paint::default_shadow()) })));
    a.on("gradient", dialogs::gradient);
    a.on("link", dialogs::link);
    a.on("alt", dialogs::alt);
    a.on("animate", dialogs::animate);

    a.on("slide-add", |v| {
        // After a title slide comes one with a title and content, and after that the same again.
        v.edit(|e| e.add_slide(1));
    });
    a.with("slide-new", |v, t| v.edit(|e| e.add_slide(t.parse().unwrap_or(1))));
    a.on("slide-copy", |v| v.edit(DeckEdit::duplicate_slide));
    a.on("slide-delete", |v| {
        if !v.edit(DeckEdit::delete_slide) {
            v.host.say("A presentation keeps one slide.");
        }
    });
    a.on("slide-next", |v| {
        let i = v.ed.borrow().slide();
        v.go_slide(i + 1);
    });
    a.on("slide-before", |v| {
        let i = v.ed.borrow().slide();
        v.go_slide(i.saturating_sub(1));
    });
    a.on("layout", dialogs::layout);
    a.on("theme", dialogs::theme);
    a.on("background", dialogs::background);
    a.on("background-picture", dialogs::background_picture);
    a.on("size", dialogs::size);
    a.on("transition", dialogs::transition);
    a.switch("notes", |v| {
        let on = v.root.end_child().is_some_and(|w| w.is_visible());
        v.notes_show(!on);
        if on {
            v.canvas.grab_focus();
        } else {
            v.notes.grab_focus();
        }
    });
    a.switch("hide", |v| {
        let on = !v.ed.borrow().this().hidden;
        v.edit(|e| e.step(0, documents_core::edit::deck::Touch::Slide, |e, i| e.set_hidden(i as i32, on)));
    });
    a.on("numbers-on", dialogs::numbers);
    a.on("present", |v| show::start(v, 0, show::Notes::Auto));
    a.on("present-here", |v| {
        let i = v.ed.borrow().slide();
        show::start(v, i, show::Notes::Auto);
    });
    a.on("present-notes", |v| {
        let i = v.ed.borrow().slide();
        show::start(v, i, show::Notes::Always);
    });
}
