//! The row of tools over a sheet.

use crate::i18n::t;
use super::SheetView;
use crate::ui;
use gtk::prelude::*;
use std::rc::Rc;

pub const CHARTS: [(&str, &str, &str); 6] = [
    ("Column chart", "0", "ed.chart::0"),
    ("Line chart", "1", "ed.chart::1"),
    ("Pie chart", "2", "ed.chart::2"),
    ("Bar chart", "3", "ed.chart::3"),
    ("Area chart", "4", "ed.chart::4"),
    ("Ring chart", "5", "ed.chart::5"),
];

pub const SHEET: &[(&str, &str)] = &[
    ("New sheet", "ed.sheet-add"),
    ("Rename…", "ed.sheet-rename"),
    ("Duplicate", "ed.sheet-copy"),
    ("Delete", "ed.sheet-delete"),
    ("", ""),
    ("Move earlier", "ed.sheet-left"),
    ("Move later", "ed.sheet-right"),
    ("Tab colour…", "ed.sheet-color"),
    ("", ""),
    ("Hide sheet", "ed.sheet-hide"),
    ("Show hidden sheet…", "ed.sheet-show"),
    ("", ""),
    ("Gridlines", "ed.grid-lines"),
    ("Protect", "ed.protect"),
];

pub const NUMBERS: [(&str, u8); 12] = [
    ("General", 0),
    ("1,234", 3),
    ("1,234.56", 4),
    ("₹1,234.56", 6),
    ("$1,234.56", 7),
    ("12 %", 2),
    ("12.34 %", 13),
    ("2026-12-24", 5),
    ("2026-12-24 14:30", 9),
    ("14:30:00", 8),
    ("1.23E+04", 11),
    ("Text", 12),
];

pub struct Tools {
    pub root: gtk::Widget,
    size: ui::SizeBox,
    number: gtk::MenuButton,
    align: gtk::MenuButton,
}

impl Tools {
    pub fn new(v: &Rc<SheetView>) -> Tools {
        let me = v.me.clone();
        let size = ui::SizeBox::new(move |s| {
            if let Some(v) = me.upgrade() {
                let half = (s.clamp(4.0, 200.0) * 2.0).round() as u16;
                v.edit(|e| e.format(1, |f| f.size = half));
                v.canvas.grab_focus();
            }
        });
        let paint = |icon: &str, tip: &str, none: &str, fill: bool| {
            let me = v.me.clone();
            ui::color_button(icon, tip, Some(none), move |c| {
                if let Some(v) = me.upgrade() {
                    let c = c.map_or(0, |c| 0xFF00_0000 | c);
                    v.edit(|e| e.format(if fill { 3 } else { 2 }, |f| if fill { f.fill = c } else { f.color = c }));
                    v.canvas.grab_focus();
                }
            })
        };
        let mut items: Vec<(&str, String)> = NUMBERS.iter().map(|n| (n.0, format!("ed.number::{}", n.1))).collect();
        items.push(("", String::new()));
        items.push(("Own format…", "ed.number-own".into()));
        let refs: Vec<(&str, &str)> = items.iter().map(|(a, b)| (*a, b.as_str())).collect();
        let number = ui::word_menu("General", "Number format", &refs);
        number.set_width_request(112);
        let align = ui::menu_button(
            "format-justify-left-symbolic",
            "Alignment",
            &[
                ("Automatic", "ed.align::0"),
                ("Left", "ed.align::1"),
                ("Centre", "ed.align::2"),
                ("Right", "ed.align::3"),
                ("Up and down", ""),
                ("Top", "ed.valign::1"),
                ("Middle", "ed.valign::2"),
                ("Bottom", "ed.valign::0"),
                ("Text in the cell", ""),
                ("Wrap text", "ed.wrap"),
                ("Shrink to fit", "ed.shrink"),
                ("Turn up", "ed.turn::90"),
                ("Slope up", "ed.turn::45"),
                ("Straight", "ed.turn::0"),
            ],
        );
        let borders = ui::menu_button(
            "voffice-borders-symbolic",
            "Borders",
            &[("All lines", "ed.border::1"), ("Around", "ed.border::2"), ("Thick around", "ed.border::5"), ("Line under", "ed.border::3"), ("Double line under", "ed.border::6"), ("Line over", "ed.border::4"), ("", ""), ("No lines", "ed.border::0")],
        );
        let sum = ui::word_menu("Σ", "Sum and other totals (Alt+=)", &[("Sum", "ed.sum::SUM"), ("Average", "ed.sum::AVERAGE"), ("Count", "ed.sum::COUNT"), ("Largest", "ed.sum::MAX"), ("Smallest", "ed.sum::MIN"), ("", ""), ("All functions…", "ed.functions")]);
        let insert = ui::menu_button(
            "list-add-symbolic",
            "Insert",
            &[
                ("Insert row above", "ed.row-insert"),
                ("Insert column left", "ed.col-insert"),
                ("Sheet", "ed.sheet-add"),
                ("Chart", ""),
                (CHARTS[0].0, CHARTS[0].2),
                (CHARTS[1].0, CHARTS[1].2),
                (CHARTS[2].0, CHARTS[2].2),
                (CHARTS[3].0, CHARTS[3].2),
                (CHARTS[4].0, CHARTS[4].2),
                (CHARTS[5].0, CHARTS[5].2),
                ("", ""),
                ("Picture…", "ed.picture"),
                ("Add comment…", "ed.note"),
                ("Today's date", "ed.date"),
                ("Time now", "ed.time"),
            ],
        );
        let data = ui::word_menu(
            "Data",
            "Sort, filter and check data",
            &[
                ("Sort A to Z", "ed.sort-up"),
                ("Sort Z to A", "ed.sort-down"),
                ("Sort…", "ed.sort"),
                ("Filter", "ed.filter"),
                ("", ""),
                ("Fill down", "ed.fill-down"),
                ("Fill right", "ed.fill-right"),
                ("Split into columns…", "ed.split"),
                ("Remove duplicates", "ed.duplicates"),
                ("Pivot table…", "ed.pivot"),
                ("", ""),
                ("Data validation…", "ed.rule"),
                ("Remove data validation", "ed.rule-clear"),
            ],
        );
        let cond = ui::menu_button(
            "voffice-marker-symbolic",
            "Conditional formatting",
            &[
                ("Highlight cells…", "ed.cond"),
                ("Largest 10", "ed.cond-top::0"),
                ("Smallest 10", "ed.cond-top::1"),
                ("Over the average", "ed.cond-top::2"),
                ("Under the average", "ed.cond-top::3"),
                ("Pictures of the numbers", ""),
                ("Bars", "ed.cond-look::bars"),
                ("Colours, low to high", "ed.cond-look::colors"),
                ("Arrows", "ed.cond-look::arrows"),
                ("Traffic lights", "ed.cond-look::circles"),
                ("", ""),
                ("Remove from the selected cells", "ed.cond-clear"),
            ],
        );
        let mut sheet: Vec<(&str, &str)> = SHEET.to_vec();
        sheet.extend([("Freeze", ""), ("Rows and columns before the cell", "ed.freeze::cell"), ("Top row", "ed.freeze::row"), ("First column", "ed.freeze::col"), ("Nothing", "ed.freeze::none")]);
        let sheet = ui::word_menu("Sheet", "The sheet and its view", &sheet);
        // The order of the Voffice apps on all devices.
        let root = ui::bar(&[
            size.root.upcast_ref(),
            ui::toggle("format-text-bold-symbolic", "Bold (Ctrl+B)", "ed.bold").upcast_ref(),
            ui::toggle("format-text-italic-symbolic", "Italic (Ctrl+I)", "ed.italic").upcast_ref(),
            ui::toggle("format-text-underline-symbolic", "Underline (Ctrl+U)", "ed.underline").upcast_ref(),
            paint("format-text-rich-symbolic", "Text colour", "Automatic", false).upcast_ref(),
            paint("voffice-fill-symbolic", "Fill colour", "No colour", true).upcast_ref(),
            borders.upcast_ref(),
            align.upcast_ref(),
            ui::separator().upcast_ref(),
            number.upcast_ref(),
            ui::icon_button("voffice-digits-more-symbolic", "More digits after the point", "ed.digits-more").upcast_ref(),
            ui::icon_button("voffice-digits-less-symbolic", "Fewer digits after the point", "ed.digits-less").upcast_ref(),
            ui::toggle("voffice-merge-symbolic", "Merge cells", "ed.merge").upcast_ref(),
            ui::separator().upcast_ref(),
            sum.upcast_ref(),
            cond.upcast_ref(),
            ui::toggle("voffice-filter-symbolic", "Filter (Ctrl+Shift+L)", "ed.filter").upcast_ref(),
            insert.upcast_ref(),
            data.upcast_ref(),
            sheet.upcast_ref(),
        ]);
        Tools { root: root.upcast(), size, number, align }
    }

    /// Shows the formats of the active cell.
    pub fn sync(&self, v: &SheetView) {
        let e = v.ed.borrow();
        let s = e.sheet();
        let (r, c) = e.active;
        let f = s.fmt_of(r, c);
        let g = &v.actions;
        ui::set_on(g, "bold", f.bold);
        ui::set_on(g, "italic", f.italic);
        ui::set_on(g, "underline", f.underline);
        ui::set_on(g, "wrap", f.wrap);
        ui::set_on(g, "shrink", f.shrink);
        ui::set_on(g, "merge", !e.area(r, c).one());
        ui::set_on(g, "filter", s.filter.is_some());
        ui::set_on(g, "protect", s.protected);
        ui::set_on(g, "grid-lines", !s.hide_gridlines);
        ui::set_choice(g, "align", &f.align.to_string());
        ui::set_choice(g, "valign", &f.valign.to_string());
        ui::set_choice(g, "turn", &f.rotation.to_string());
        ui::set_choice(g, "number", &f.num.to_string());
        let name = NUMBERS.iter().find(|n| n.1 == f.num).map_or("Own format", |n| n.0);
        let name = &*t(name);
        if self.number.label().as_deref() != Some(name) {
            self.number.set_label(name);
        }
        let icon = ["format-justify-left-symbolic", "format-justify-left-symbolic", "format-justify-center-symbolic", "format-justify-right-symbolic"][usize::from(f.align.min(3))];
        if self.align.icon_name().as_deref() != Some(icon) {
            self.align.set_icon_name(icon);
        }
        self.size.show(Some(if f.size > 0 { f32::from(f.size) / 2.0 } else { 11.0 }));
        let many = !e.range().one();
        ui::enable(g, "merge", many || !e.area(r, c).one());
    }
}
