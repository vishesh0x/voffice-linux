//! The row of tools over a slide.

use crate::i18n::t;
use super::{commands, DeckView, Tool};
use crate::{brand, ui};
use documents_core::slides::geom;
use documents_core::slides::model::LineFmt;
use documents_core::slides::style::{Fill, Line};
use gtk::prelude::*;
use std::rc::Rc;

pub const LAYOUTS: [(&str, u32); 9] = [
    ("Title slide", 0),
    ("Title and content", 1),
    ("Two contents", 5),
    ("Comparison", 6),
    ("Section title", 2),
    ("Title only", 3),
    ("Content with caption", 7),
    ("Picture with caption", 8),
    ("Blank", 4),
];

pub const ARRANGE: &[(&str, &str)] = &[
    ("Bring to front", "ed.order::2"),
    ("Bring forward", "ed.order::0"),
    ("Send backward", "ed.order::1"),
    ("Send to back", "ed.order::3"),
    ("", ""),
    ("Group", "ed.group"),
    ("Ungroup", "ed.ungroup"),
];

pub const SLIDE: &[(&str, &str)] = &[
    ("Change layout…", "ed.layout"),
    ("Themes…", "ed.theme"),
    ("Background…", "ed.background"),
    ("Background picture…", "ed.background-picture"),
    ("Slide size…", "ed.size"),
    ("Transition…", "ed.transition"),
    ("Hide in slide show", "ed.hide"),
    ("Slide numbers", "ed.numbers-on"),
    ("", ""),
    ("Notes for the speaker", "ed.notes"),
];

pub struct Tools {
    pub root: gtk::Widget,
    font: ui::FontButton,
    size: ui::SizeBox,
    words: gtk::Box,
    look: gtk::Box,
    align: gtk::MenuButton,
}

/// A page with pictures of all shapes. `pick` gets the name of the shape.
fn shape_button(v: &Rc<DeckView>) -> gtk::MenuButton {
    let pop = gtk::Popover::new();
    let col = gtk::Box::new(gtk::Orientation::Vertical, 4);
    for (id, names) in geom::menu() {
        let title = match id {
            "lines" => "Lines",
            "basic" => "Basic shapes",
            "arrows" => "Arrows",
            "flowchart" => "Flow chart",
            "stars" => "Stars and banners",
            _ => "Speech",
        };
        let l = gtk::Label::builder().label(title).xalign(0.0).margin_top(4).build();
        l.add_css_class("label-caps");
        col.append(&l);
        let flow = gtk::Grid::builder().row_spacing(2).column_spacing(2).build();
        let mut list: Vec<(String, bool)> = names.iter().map(|n| (n.to_string(), false)).collect();
        if id == "lines" {
            list.insert(1, ("line".into(), true));
            list.retain(|n| n.0 != "straightConnector1");
        }
        for (i, (kind, arrow)) in list.into_iter().enumerate() {
            let tip = name_of(&kind, arrow);
            let area = gtk::DrawingArea::builder().content_width(24).content_height(22).accessible_role(gtk::AccessibleRole::Presentation).build();
            let k = kind.clone();
            area.set_draw_func(move |_, cr, w, h| {
                let c = brand::color(brand::INK);
                cr.set_source_rgba(c.red().into(), c.green().into(), c.blue().into(), 1.0);
                cr.translate(3.0, 3.0);
                voffice_draw::slide::icon(cr, &k, f64::from(w) - 6.0, f64::from(h) - 6.0, arrow);
            });
            let b = gtk::Button::builder().child(&area).tooltip_text(&tip).build();
            b.add_css_class("flat");
            b.add_css_class("shape-pick");
            ui::name(&b, &tip);
            let (me, pop, line) = (v.me.clone(), pop.clone(), id == "lines");
            b.connect_clicked(move |_| {
                pop.popdown();
                if let Some(v) = me.upgrade() {
                    v.set_tool(Some(if line { Tool::Line(kind.clone(), arrow) } else { Tool::Shape(kind.clone()) }));
                }
            });
            flow.attach(&b, (i % 9) as i32, (i / 9) as i32, 1, 1);
        }
        col.append(&flow);
    }
    pop.set_child(Some(&gtk::ScrolledWindow::builder().child(&col).min_content_height(360).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_width(true).build()));
    let b = gtk::MenuButton::builder().icon_name("voffice-shape-symbolic").tooltip_text(&*t("Shapes and lines")).popover(&pop).focus_on_click(false).build();
    b.add_css_class("flat");
    ui::name(&b, "Shapes and lines");
    b
}

/// "roundRect" becomes "Round rect", which is enough for a tip and a screen reader.
fn name_of(kind: &str, arrow: bool) -> String {
    let known = match kind {
        "line" if arrow => "Arrow",
        "line" => "Line",
        "rect" => "Rectangle",
        "roundRect" => "Rounded rectangle",
        "ellipse" => "Ellipse",
        "rtTriangle" => "Right triangle",
        "plus" => "Cross",
        "can" => "Cylinder",
        "wedgeRectCallout" => "Speech box",
        "wedgeRoundRectCallout" => "Rounded speech box",
        "wedgeEllipseCallout" => "Speech balloon",
        "cloudCallout" => "Thought cloud",
        "homePlate" => "Pentagon arrow",
        "irregularSeal1" => "Bang",
        "irregularSeal2" => "Big bang",
        "smileyFace" => "Smile",
        "ribbon2" => "Ribbon",
        _ => "",
    };
    if !known.is_empty() {
        return t(known).into_owned();
    }
    let mut out = String::new();
    for c in kind.replace("flowChart", "").chars() {
        if out.is_empty() {
            out.extend(c.to_uppercase());
        } else if c.is_ascii_uppercase() || (c.is_ascii_digit() && !out.ends_with(|d: char| d.is_ascii_digit())) {
            out.push(' ');
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

impl Tools {
    pub fn new(v: &Rc<DeckView>) -> Tools {
        let me = v.me.clone();
        let font = ui::FontButton::new(move |f| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.format(0, &LineFmt { font: Some(f.into()), ..Default::default() }));
                v.canvas.grab_focus();
            }
        });
        let me = v.me.clone();
        let size = ui::SizeBox::new(move |s| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.format(21, &LineFmt { size_pt: Some(s.clamp(1.0, 800.0)), ..Default::default() }));
                v.canvas.grab_focus();
            }
        });
        let me = v.me.clone();
        let color = ui::color_button("format-text-rich-symbolic", "Text colour", None, move |c| {
            if let (Some(v), Some(c)) = (me.upgrade(), c) {
                v.edit(|e| e.format(22, &LineFmt { color: Some((0xFF00_0000 | c) as i32), ..Default::default() }));
                v.canvas.grab_focus();
            }
        });
        let me = v.me.clone();
        let fill = ui::color_button("voffice-fill-symbolic", "Fill colour", Some("No fill"), move |c| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.style(23, |s| s.fill = Some(c.map_or(Fill::None, |c| Fill::Solid(0xFF00_0000 | c)))));
                v.canvas.grab_focus();
            }
        });
        let me = v.me.clone();
        let line = ui::color_button("voffice-borders-symbolic", "Outline", Some("No line"), move |c| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| {
                    e.style(24, |s| {
                        let old = s.line.clone().unwrap_or(Line { color: None, width_pt: 1.5, dash: documents_core::slides::style::Dash::Solid, head: 0, tail: 0 });
                        s.line = Some(Line { color: c.map(|c| 0xFF00_0000 | c), width_pt: if old.width_pt > 0.0 { old.width_pt } else { 1.5 }, ..old });
                    })
                });
                v.canvas.grab_focus();
            }
        });
        let align = ui::menu_button(
            "format-justify-left-symbolic",
            "Alignment and line spacing",
            &[
                ("Align left", "ed.align::0"),
                ("Align centre", "ed.align::1"),
                ("Align right", "ed.align::2"),
                ("Line spacing", ""),
                ("Tight", "ed.line::0.9"),
                ("Single", "ed.line::1"),
                ("1.5 lines", "ed.line::1.5"),
                ("Double", "ed.line::2"),
            ],
        );
        let me = v.me.clone();
        let grid = ui::table_button(move |r, c| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.add_table(r, c));
                v.canvas.grab_focus();
            }
        });
        let new = ui::menu_button("voffice-layout-symbolic", "New slide with a layout", &[]);
        let me = v.me.clone();
        // Made new each time it opens, because the layouts come from the file.
        new.set_create_popup_func(move |b| {
            let Some(v) = me.upgrade() else { return };
            let pop = gtk::Popover::new();
            let (me, p) = (v.me.clone(), pop.downgrade());
            pop.set_child(Some(&super::dialogs::layout_cards(&v, move |k| {
                if let Some(p) = p.upgrade() {
                    p.popdown();
                }
                if let Some(v) = me.upgrade() {
                    v.edit(|e| match &k {
                        super::dialogs::Layout::Own(part) => e.add_slide_of(part),
                        super::dialogs::Layout::Usual(k) => e.add_slide(*k),
                    });
                    v.canvas.grab_focus();
                }
            })));
            b.set_popover(Some(&pop));
        });

        let words = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let look = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        let put = |b: &gtk::Box, l: &[&gtk::Widget]| l.iter().for_each(|w| b.append(*w));
        put(
            &words,
            &[
                ui::separator().upcast_ref(),
                font.root.upcast_ref(),
                size.root.upcast_ref(),
                ui::toggle("format-text-bold-symbolic", "Bold (Ctrl+B)", "ed.bold").upcast_ref(),
                ui::toggle("format-text-italic-symbolic", "Italic (Ctrl+I)", "ed.italic").upcast_ref(),
                ui::toggle("format-text-underline-symbolic", "Underline (Ctrl+U)", "ed.underline").upcast_ref(),
                color.upcast_ref(),
                ui::toggle("view-list-bullet-symbolic", "Bulleted list (Ctrl+Shift+8)", "ed.bullets").upcast_ref(),
                ui::toggle("view-list-ordered-symbolic", "Numbered list (Ctrl+Shift+7)", "ed.numbers").upcast_ref(),
                align.upcast_ref(),
            ],
        );
        let lines = ui::menu_button(
            "voffice-pen-symbolic",
            "Line and effects",
            &[
                ("Line width", ""),
                ("¾ point", "ed.line-width::0.75"),
                ("1½ points", "ed.line-width::1.5"),
                ("3 points", "ed.line-width::3"),
                ("6 points", "ed.line-width::6"),
                ("Line kind", ""),
                ("Solid", "ed.dash::0"),
                ("Dots", "ed.dash::1"),
                ("Dashes", "ed.dash::2"),
                ("Line ends", ""),
                ("Plain", "ed.ends::0"),
                ("Arrow at the end", "ed.ends::1"),
                ("Arrow at both ends", "ed.ends::2"),
                ("", ""),
                ("Shadow", "ed.shadow"),
                ("Colour gradient…", "ed.gradient"),
            ],
        );
        let arrange = ui::menu_button("voffice-order-symbolic", "Arrange", &{
            let mut l = ARRANGE.to_vec();
            l.extend([
                ("Line up", ""),
                ("Left", "ed.line-up::left"),
                ("Centre", "ed.line-up::center"),
                ("Right", "ed.line-up::right"),
                ("Top", "ed.line-up::top"),
                ("Middle", "ed.line-up::middle"),
                ("Bottom", "ed.line-up::bottom"),
                ("Space evenly across", "ed.spread::across"),
                ("Space evenly down", "ed.spread::down"),
                ("Turn", ""),
                ("Rotate right", "ed.turn::90"),
                ("Rotate left", "ed.turn::-90"),
                ("Flip left to right", "ed.flip::h"),
                ("Flip upside down", "ed.flip::v"),
                ("Exact place and size…", "ed.place"),
            ]);
            l
        });
        put(&look, &[ui::separator().upcast_ref(), fill.upcast_ref(), line.upcast_ref(), lines.upcast_ref(), arrange.upcast_ref(), ui::icon_button("voffice-transition-symbolic", "Animation of the object", "ed.animate").upcast_ref()]);

        let root = ui::bar(&[
            new.upcast_ref(),
            ui::separator().upcast_ref(),
            ui::icon_button("voffice-textbox-symbolic", "Text box", "ed.text-box").upcast_ref(),
            shape_button(v).upcast_ref(),
            ui::icon_button("insert-image-symbolic", "Picture", "ed.picture").upcast_ref(),
            grid.upcast_ref(),
            ui::menu_button("voffice-chart-symbolic", "Chart", &[("Column chart", "ed.chart::0"), ("Bar chart", "ed.chart::1"), ("Line chart", "ed.chart::2"), ("Pie chart", "ed.chart::3")]).upcast_ref(),
            words.upcast_ref(),
            look.upcast_ref(),
            ui::separator().upcast_ref(),
            ui::word_menu("Slide", "The slide and its look", SLIDE).upcast_ref(),
        ]);
        Tools { root: root.upcast(), font, size, words, look, align }
    }

    pub fn sync(&self, v: &DeckView) {
        let (some, line, slide) = {
            let mut e = v.ed.borrow_mut();
            (!e.selected.is_empty(), e.sample(), (e.this().hidden, e.selected.len()))
        };
        let g = &v.actions;
        self.words.set_visible(line.is_some());
        self.look.set_visible(some);
        ui::set_on(g, "hide", slide.0);
        ui::enable(g, "group", slide.1 > 1);
        for a in ["cut", "copy", "delete", "duplicate"] {
            ui::enable(g, a, true);
        }
        if let Some(l) = line {
            ui::set_on(g, "bold", l.bold);
            ui::set_on(g, "italic", l.italic);
            ui::set_on(g, "underline", l.underline);
            ui::set_on(g, "bullets", l.list == 1);
            ui::set_on(g, "numbers", l.list == 2);
            let a = commands::align_of(v, &l);
            ui::set_choice(g, "align", &a.to_string());
            ui::set_choice(g, "line", &((l.spacing * 100.0).round() / 100.0).to_string());
            let icon = ["format-justify-left-symbolic", "format-justify-center-symbolic", "format-justify-right-symbolic"][a.clamp(0, 2) as usize];
            if self.align.icon_name().as_deref() != Some(icon) {
                self.align.set_icon_name(icon);
            }
            self.font.show(l.font.as_deref().unwrap_or(&t("Theme font")));
            self.size.show(Some(l.size_pt));
        }
    }
}
