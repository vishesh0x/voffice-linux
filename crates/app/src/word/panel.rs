//! The side list of a document: headings, comments and notes.

use super::{dialogs, WordView};
use crate::ui;
use documents_core::doc::threads;
use gtk::prelude::*;
use gtk::glib;
use std::cell::RefCell;
use std::rc::Rc;
use documents_core::edit::word::Kind;

pub struct Panel {
    pub root: gtk::Widget,
    outline: gtk::ListBox,
    comments: gtk::Box,
    stack: gtk::Stack,
    shown: RefCell<Vec<(usize, i32, String)>>,
    shown_comments: RefCell<Vec<documents_core::doc::Comment>>,
}

fn empty(title: &str, words: &str) -> gtk::Box {
    let b = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(6).margin_top(28).margin_start(16).margin_end(16).build();
    let t = gtk::Label::builder().label(title).wrap(true).justify(gtk::Justification::Center).build();
    t.add_css_class("heading2");
    let w = gtk::Label::builder().label(words).wrap(true).justify(gtk::Justification::Center).build();
    w.add_css_class("words");
    b.append(&t);
    b.append(&w);
    b
}

impl Panel {
    pub fn new(v: &Rc<WordView>) -> Panel {
        let outline = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        outline.add_css_class("navigation-sidebar");
        ui::name(&outline, "Headings");
        outline.set_placeholder(Some(&empty("No headings yet.", "Give a line the style Heading 1, and it shows here.")));
        let me = Rc::downgrade(v);
        outline.connect_row_activated(move |_, r| {
            if let Some(v) = me.upgrade() {
                let p = v.panel.borrow().as_ref().and_then(|p| p.shown.borrow().get(r.index() as usize).map(|h| h.0));
                if let Some(p) = p {
                    v.show_para(p);
                }
            }
        });
        let comments = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(8).margin_top(8).margin_bottom(8).margin_start(8).margin_end(8).build();
        let scroll = |w: &gtk::Widget| gtk::ScrolledWindow::builder().child(w).hscrollbar_policy(gtk::PolicyType::Never).vexpand(true).build();
        let stack = gtk::Stack::new();
        stack.add_titled(&scroll(outline.upcast_ref()), Some("outline"), "Headings");
        stack.add_titled(&scroll(comments.upcast_ref()), Some("comments"), "Comments");
        let sw = gtk::StackSwitcher::builder().stack(&stack).margin_top(6).margin_bottom(6).margin_start(8).margin_end(8).build();
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&sw);
        col.append(&stack);
        let p = Panel { root: col.upcast(), outline, comments, stack, shown: Default::default(), shown_comments: Default::default() };
        p.refresh(v);
        p.draw_comments(v);
        p
    }

    pub fn show_comments(&self) {
        self.stack.set_visible_child_name("comments");
    }

    pub fn refresh(&self, v: &WordView) {
        let e = v.ed.borrow();
        let o = e.outline();
        if *self.shown.borrow() != o {
            while let Some(r) = self.outline.row_at_index(0) {
                self.outline.remove(&r);
            }
            for (_, level, t) in &o {
                let l = gtk::Label::builder().label(t.trim()).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).margin_start((level - 1) * 14).build();
                l.add_css_class("name");
                if *level > 1 {
                    l.add_css_class("dim-label");
                }
                self.outline.append(&l);
            }
            self.shown.replace(o);
        }
        if *self.shown_comments.borrow() != e.doc.comments {
            drop(e);
            self.draw_comments(v);
        }
    }

    fn draw_comments(&self, v: &WordView) {
        while let Some(c) = self.comments.first_child() {
            self.comments.remove(&c);
        }
        let all = v.ed.borrow().doc.comments.clone();
        if all.is_empty() {
            self.comments.append(&empty("No comments.", "Select some text and press Ctrl+Alt+M to write one."));
        }
        let paras: Vec<Option<usize>> = all.iter().map(|c| c.para).collect();
        let parents: Vec<Option<usize>> = all.iter().map(|c| c.parent).collect();
        for (k, depth) in threads::order(&paras, &parents) {
            let c = &all[k];
            let card = gtk::Box::builder().orientation(gtk::Orientation::Vertical).spacing(4).margin_start(depth.min(3) as i32 * 14).build();
            card.add_css_class("comment-card");
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            let who = gtk::Label::builder().label(if c.author.is_empty() { "Author" } else { &c.author }).xalign(0.0).hexpand(true).ellipsize(gtk::pango::EllipsizeMode::End).build();
            who.add_css_class("name");
            let when = gtk::Label::new(Some(c.date.get(..10).unwrap_or("")));
            when.add_css_class("data");
            top.append(&who);
            top.append(&when);
            card.append(&top);
            if !c.quote.is_empty() {
                let q = gtk::Label::builder().label(format!("“{}”", c.quote)).xalign(0.0).wrap(true).lines(2).ellipsize(gtk::pango::EllipsizeMode::End).build();
                q.add_css_class("words");
                card.append(&q);
            }
            let t = gtk::Label::builder().label(&c.text).xalign(0.0).wrap(true).wrap_mode(gtk::pango::WrapMode::WordChar).selectable(true).build();
            if c.done {
                t.add_css_class("dim-label");
            }
            card.append(&t);
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 2);
            let me = v.me.clone();
            let add = |label: &str, f: Box<dyn Fn(&Rc<WordView>)>| {
                let b = gtk::Button::with_label(label);
                b.add_css_class("flat");
                b.add_css_class("caption");
                let me = me.clone();
                b.connect_clicked(move |_| {
                    if let Some(v) = me.upgrade() {
                        f(&v);
                    }
                });
                row.append(&b);
            };
            if let Some(p) = c.para {
                add("Show", Box::new(move |v| v.show_para(p)));
            }
            add("Reply", Box::new(move |v| dialogs::reply(v, k)));
            if c.parent.is_none() {
                let done = c.done;
                add(if done { "Reopen" } else { "Resolve" }, Box::new(move |v| {
                    v.edit(|e| e.set_rest(Kind::Other, |d| d.comments[k].done = !done));
                }));
            }
            add("Delete", Box::new(move |v| {
                v.edit(|e| e.delete_comment(k));
            }));
            card.append(&row);
            self.comments.append(&card);
        }
        self.shown_comments.replace(all);
    }
}

/// The name of the user, for comments and recorded changes.
pub fn author() -> String {
    let n = glib::real_name().to_string_lossy().trim().to_string();
    if n.is_empty() || n == "Unknown" { glib::user_name().to_string_lossy().into_owned() } else { n }
}
