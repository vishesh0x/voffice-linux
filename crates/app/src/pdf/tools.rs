//! The row of tools over a PDF.

use super::{PdfView, Tool};
use crate::ui;
use gtk::prelude::*;
use std::rc::Rc;

pub const PAGE: &[(&str, &str)] = &[
    ("Turn right", "ed.turn::90"),
    ("Turn left", "ed.turn::-90"),
    ("Duplicate", "ed.page-copy"),
    ("Crop…", "ed.crop"),
    ("Save the pages as a file…", "ed.extract"),
    ("", ""),
    ("Add an empty page", "ed.page-blank"),
    ("Add pages from a file…", "ed.page-file"),
    ("", ""),
    ("Delete", "ed.page-delete"),
];

pub const DOCUMENT: &[(&str, &str)] = &[
    ("Page numbers…", "ed.numbers"),
    ("Header and footer…", "ed.header"),
    ("Watermark…", "ed.watermark"),
    ("", ""),
    ("Split into files…", "ed.split"),
    ("Make the file smaller", "ed.optimise"),
    ("Fix the marks on the pages…", "ed.flatten"),
    ("Convert to PDF/A", "ed.archive"),
    ("", ""),
    ("Remove parts for good…", "ed.redact"),
    ("Title and author…", "ed.metadata"),
    ("Check the signatures", "ed.verify"),
];

const SHAPES: &[(&str, &str)] = &[("Line", "ed.tool::line"), ("Arrow", "ed.tool::arrow"), ("Box", "ed.tool::box"), ("Ellipse", "ed.tool::ellipse")];

pub const TOOLS: [(&str, Tool); 12] = [
    ("select", Tool::Select),
    ("pen", Tool::Pen),
    ("marker", Tool::Marker),
    ("eraser", Tool::Eraser),
    ("line", Tool::Line),
    ("arrow", Tool::Arrow),
    ("box", Tool::Box),
    ("ellipse", Tool::Ellipse),
    ("text", Tool::Text),
    ("note", Tool::Note),
    ("sign", Tool::Sign),
    ("redact", Tool::Redact),
];

pub struct Tools {
    pub root: gtk::Widget,
    draw: gtk::Box,
    shapes: gtk::MenuButton,
}

impl Tools {
    pub fn new(v: &Rc<PdfView>) -> Tools {
        let tool = |icon: &str, tip: &str, id: &str| {
            let b = ui::toggle(icon, tip, "ed.tool");
            b.set_action_target_value(Some(&id.to_variant()));
            b
        };
        let me = v.me.clone();
        let color = ui::color_button("voffice-fill-symbolic", "Colour of the pen, the shapes and the text", None, move |c| {
            if let (Some(v), Some(c)) = (me.upgrade(), c) {
                v.ink.set(c);
                v.canvas.grab_focus();
            }
        });
        let shapes = ui::menu_button("voffice-shape-symbolic", "Lines and shapes", SHAPES);
        let draw = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        draw.append(&color);
        draw.append(&ui::word_menu("Width", "Width of the pen and the lines", &[("Thin", "ed.width::1"), ("Medium", "ed.width::2"), ("Thick", "ed.width::4"), ("Very thick", "ed.width::8")]));
        let l: Vec<gtk::Widget> = vec![
            tool("voffice-select-symbolic", "Select text and marks (Esc)", "select").upcast(),
            ui::separator().upcast(),
            ui::menu_button("voffice-highlight-symbolic", "Mark the selected text (Ctrl+H is yellow)", &[("Yellow", "ed.highlight::FFD54A"), ("Green", "ed.highlight::8BD17C"), ("Blue", "ed.highlight::7FBBF0"), ("Pink", "ed.highlight::F59BBB"), ("Orange", "ed.highlight::FFB36B")]).upcast(),
            ui::icon_button("format-text-underline-symbolic", "Underline the selected text (Ctrl+U)", "ed.underline").upcast(),
            ui::icon_button("format-text-strikethrough-symbolic", "Strike out the selected text", "ed.strike").upcast(),
            ui::separator().upcast(),
            tool("voffice-comment-symbolic", "Put a note on the page", "note").upcast(),
            tool("voffice-textbox-symbolic", "Write text on the page", "text").upcast(),
            tool("voffice-pen-symbolic", "Draw", "pen").upcast(),
            tool("voffice-marker-symbolic", "Marker pen", "marker").upcast(),
            shapes.clone().upcast(),
            tool("voffice-erase-symbolic", "Erase drawings", "eraser").upcast(),
            draw.clone().upcast(),
            ui::icon_button("voffice-sign-symbolic", "Sign with your hand…", "ed.sign").upcast(),
            ui::separator().upcast(),
            ui::icon_button("object-rotate-right-symbolic", "Turn the page (Ctrl+R)", "ed.turn-right").upcast(),
            ui::word_menu("Page", "Pages: turn, add, delete, save", PAGE).upcast(),
            ui::word_menu("Document", "The whole file", DOCUMENT).upcast(),
        ];
        let l: Vec<&gtk::Widget> = l.iter().collect();
        Tools { root: ui::bar(&l).upcast(), draw, shapes }
    }

    pub fn sync(&self, v: &PdfView) {
        let t = v.tool.get();
        self.draw.set_sensitive(!matches!(t, Tool::Select | Tool::Note | Tool::Sign | Tool::Eraser | Tool::Redact));
        let on = matches!(t, Tool::Line | Tool::Arrow | Tool::Box | Tool::Ellipse);
        if on { self.shapes.add_css_class("on") } else { self.shapes.remove_css_class("on") }
        let id = TOOLS.iter().find(|x| x.1 == t).map_or("select", |x| x.0);
        ui::set_choice(&v.actions, "tool", id);
        let some = v.ed.borrow().has_selection();
        ["copy", "highlight", "underline", "strike"].iter().for_each(|a| ui::enable(&v.actions, a, some));
        let mark = v.mark.borrow().is_some();
        ["mark-edit", "mark-delete"].iter().for_each(|a| ui::enable(&v.actions, a, mark));
        ui::enable(&v.actions, "page-delete", v.ed.borrow().pages() > 1);
    }
}
