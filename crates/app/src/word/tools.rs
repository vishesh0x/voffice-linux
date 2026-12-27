//! The row of tools over a document.

use crate::i18n::t;
use super::commands::{self, STYLES};
use super::WordView;
use crate::ui;
use documents_core::doc::PStyle;
use gtk::prelude::*;
use std::rc::Rc;
use documents_core::edit::word::Kind;

pub const TABLE: [(&str, &str); 27] = [
    ("", ""),
    ("Insert row above", "ed.row-above"),
    ("Insert row below", "ed.row-below"),
    ("Insert column left", "ed.col-left"),
    ("Insert column right", "ed.col-right"),
    ("", ""),
    ("Merge cells", "ed.cells-merge"),
    ("Split cell", "ed.cell-split"),
    ("", ""),
    ("Text at the top", "ed.cell-place::0"),
    ("Text in the middle", "ed.cell-place::1"),
    ("Text at the bottom", "ed.cell-place::2"),
    ("", ""),
    ("Lines on or off", "ed.table-lines"),
    ("First row on every page", "ed.table-header"),
    ("Fit columns to text", "ed.table-fit"),
    ("Columns of equal width", "ed.table-even"),
    ("", ""),
    ("Sort rows A to Z", "ed.table-sort-up"),
    ("Sort rows Z to A", "ed.table-sort-down"),
    ("", ""),
    ("Delete row", "ed.row-delete"),
    ("Delete column", "ed.col-delete"),
    ("Delete table", "ed.table-delete"),
    ("", ""),
    ("Link…", "ed.link"),
    ("Comment…", "ed.comment"),
];

pub struct Tools {
    pub root: gtk::Widget,
    style: gtk::MenuButton,
    font: ui::FontButton,
    size: ui::SizeBox,
    align: gtk::MenuButton,
    table: gtk::Box,
    picture: gtk::MenuButton,
    review: gtk::Box,
}

impl Tools {
    pub fn new(v: &Rc<WordView>) -> Tools {
        let mut items: Vec<(&str, String)> = vec![("", String::new())];
        items.extend(STYLES.iter().map(|s| (s.2, format!("ed.style::{}", s.1))));
        let ids: Vec<String> = v.ed.borrow().doc.looks.by_id.iter().map(|l| l.0.clone()).collect();
        let own = documents_core::core_more::custom_style_names(&ids);
        if !own.is_empty() {
            items.push(("Styles of this file", String::new()));
            items.extend(own.iter().map(|n| (n.as_str(), format!("ed.style::own:VofficeCustom:{n}"))));
        }
        let refs: Vec<(&str, &str)> = items.iter().map(|(a, b)| (*a, b.as_str())).collect();
        let style = gtk::MenuButton::builder().label(&*t("Body text")).tooltip_text(&*t("Paragraph style")).menu_model(&ui::menu(&refs)).focus_on_click(false).width_request(120).build();
        style.add_css_class("flat");
        ui::name(&style, "Paragraph style");

        let me = Rc::downgrade(v);
        let font = ui::FontButton::new(move |f| {
            if let Some(v) = me.upgrade() {
                commands::set_font(&v, f);
                v.canvas.grab_focus();
            }
        });
        let me = Rc::downgrade(v);
        let size = ui::SizeBox::new(move |s| {
            if let Some(v) = me.upgrade() {
                commands::set_size(&v, s);
                v.canvas.grab_focus();
            }
        });
        let me = Rc::downgrade(v);
        let color = ui::color_button("format-text-rich-symbolic", "Text colour", Some("Automatic"), move |c| {
            if let Some(v) = me.upgrade() {
                let c = c.map_or(0, |c| (0xFF00_0000 | c) as i32);
                v.edit(|e| e.format(Kind::Live(2), |r| r.color = c));
                v.canvas.grab_focus();
            }
        });
        let me = Rc::downgrade(v);
        let high = ui::color_button("voffice-marker-symbolic", "Highlight colour", Some("No highlight"), move |c| {
            if let Some(v) = me.upgrade() {
                let c = c.map_or(0, |c| (0xFF00_0000 | c) as i32);
                v.edit(|e| e.format(Kind::Live(3), |r| r.hl = c));
                v.canvas.grab_focus();
            }
        });
        let more = ui::menu_button(
            "view-more-horizontal-symbolic",
            "More text formats",
            &[
                ("Strikethrough", "ed.strike"),
                ("Superscript", "ed.superscript"),
                ("Subscript", "ed.subscript"),
                ("Small capitals", "ed.small-caps"),
                ("Hidden text", "ed.hidden"),
                ("Show hidden text", "ed.show-hidden"),
                ("Change case", ""),
                ("Sentence case", "ed.case::0"),
                ("lower case", "ed.case::1"),
                ("UPPER CASE", "ed.case::2"),
                ("Title Case", "ed.case::3"),
                ("", ""),
                ("Large first letter", "ed.drop-cap"),
                ("Clear formats", "ed.clear"),
                ("", ""),
                ("Check spelling and grammar…", "ed.check"),
                ("Word count…", "ed.count"),
            ],
        );
        let align = ui::menu_button(
            "format-justify-left-symbolic",
            "Alignment and line spacing",
            &[
                ("Align left", "ed.align::0"),
                ("Centre", "ed.align::1"),
                ("Align right", "ed.align::2"),
                ("Justify", "ed.align::3"),
                ("Text from right to left", "ed.right-to-left"),
                ("Line spacing", ""),
                ("As in the style", "ed.line::0"),
                ("Single", "ed.line::1"),
                ("1.15 lines", "ed.line::1.15"),
                ("1.5 lines", "ed.line::1.5"),
                ("Double", "ed.line::2"),
                ("", ""),
                ("Paragraph…", "ed.paragraph"),
            ],
        );
        let insert = ui::menu_button(
            "list-add-symbolic",
            "Insert",
            &[
                ("Picture…", "ed.picture"),
                ("Text box…", "ed.text-box"),
                ("Equation…", "ed.equation"),
                ("Link…", "ed.link"),
                ("", ""),
                ("Comment…", "ed.comment"),
                ("Footnote…", "ed.footnote"),
                ("Endnote…", "ed.endnote"),
                ("Bookmark…", "ed.bookmark"),
                ("", ""),
                ("Page break", "ed.page-break"),
                ("Section break", "ed.section-break"),
                ("Today's date", "ed.date"),
                ("", ""),
                ("Header and footer…", "ed.headers"),
                ("Page setup…", "ed.page-setup"),
                ("Mail merge…", "ed.merge"),
            ],
        );
        let me = Rc::downgrade(v);
        let grid = ui::table_button(move |r, c| {
            if let Some(v) = me.upgrade() {
                v.actions.activate_action("table", Some(&format!("{r}x{c}").to_variant()));
            }
        });
        let table = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        table.append(&ui::separator());
        let tm = gtk::MenuButton::builder().label(&*t("Table")).menu_model(&ui::menu(&TABLE)).focus_on_click(false).build();
        tm.add_css_class("flat");
        table.append(&tm);
        let me = Rc::downgrade(v);
        table.append(&ui::color_button("voffice-fill-symbolic", "Cell colour", Some("No colour"), move |c| {
            if let Some(v) = me.upgrade() {
                v.edit(|e| e.set_cells(Some(c.map_or(0, |c| (0xFF00_0000 | c) as i32)), None));
                v.canvas.grab_focus();
            }
        }));
        let picture = gtk::MenuButton::builder()
            .label(&*t("Picture"))
            .focus_on_click(false)
            .menu_model(&ui::menu(&[
                ("Width", ""),
                ("25 % of the text", "ed.picture-width::25"),
                ("50 % of the text", "ed.picture-width::50"),
                ("75 % of the text", "ed.picture-width::75"),
                ("Full width", "ed.picture-width::100"),
                ("", ""),
                ("Turn right", "ed.picture-turn"),
                ("Replace…", "ed.picture-replace"),
                ("Save as a file…", "ed.picture-save"),
            ]))
            .build();
        picture.add_css_class("flat");
        // The review tools have a row of their own, which shows only when there is something to review.
        let review = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        review.add_css_class("format-bar");
        let l = gtk::Label::builder().label(&*t("Recorded changes")).margin_start(8).margin_end(6).build();
        l.add_css_class("words");
        review.append(&l);
        review.append(&ui::icon_button("go-previous-symbolic", "Previous change", "ed.change-previous"));
        review.append(&ui::icon_button("go-next-symbolic", "Next change", "ed.change-next"));
        review.append(&ui::text_button("Accept", "Accept this change", "ed.change-accept"));
        review.append(&ui::text_button("Reject", "Reject this change", "ed.change-reject"));
        review.append(&ui::text_button("Accept all", "Accept all changes", "ed.change-accept-all"));
        review.append(&ui::text_button("Reject all", "Reject all changes", "ed.change-reject-all"));
        let show = gtk::CheckButton::builder().label(&*t("Show them")).action_name("ed.show-changes").margin_start(6).build();
        review.append(&show);
        let review = ui::sideways(&review, "Recorded changes");

        let root = ui::bar(&[
            style.upcast_ref(),
            font.root.upcast_ref(),
            size.root.upcast_ref(),
            ui::separator().upcast_ref(),
            ui::toggle("format-text-bold-symbolic", "Bold (Ctrl+B)", "ed.bold").upcast_ref(),
            ui::toggle("format-text-italic-symbolic", "Italic (Ctrl+I)", "ed.italic").upcast_ref(),
            ui::toggle("format-text-underline-symbolic", "Underline (Ctrl+U)", "ed.underline").upcast_ref(),
            color.upcast_ref(),
            high.upcast_ref(),
            more.upcast_ref(),
            ui::separator().upcast_ref(),
            ui::toggle("view-list-bullet-symbolic", "Bulleted list (Ctrl+Shift+8)", "ed.bullets").upcast_ref(),
            ui::toggle("view-list-ordered-symbolic", "Numbered list (Ctrl+Shift+7)", "ed.numbers").upcast_ref(),
            ui::icon_button("format-indent-less-symbolic", "Less indent (Ctrl+Shift+M)", "ed.outdent").upcast_ref(),
            ui::icon_button("format-indent-more-symbolic", "More indent (Ctrl+M)", "ed.indent").upcast_ref(),
            align.upcast_ref(),
            ui::separator().upcast_ref(),
            grid.upcast_ref(),
            insert.upcast_ref(),
            ui::toggle("document-edit-symbolic", "Record changes (Ctrl+Shift+E)", "ed.track").upcast_ref(),
            table.upcast_ref(),
            picture.upcast_ref(),
        ]);
        let col = gtk::Box::new(gtk::Orientation::Vertical, 0);
        col.append(&root);
        col.append(&review);
        col.append(&v.merge.root);
        Tools { root: col.upcast(), style, font, size, align, table, picture, review }
    }

    /// Shows the formats of the selection.
    pub fn sync(&self, v: &WordView) {
        let e = v.ed.borrow();
        let g = &v.actions;
        let l = if e.has_selection() { e.selected_runs() } else { vec![e.typing_format()] };
        let all = |f: fn(&documents_core::doc::Run) -> bool| !l.is_empty() && l.iter().all(f);
        ui::set_on(g, "bold", all(|r| r.b));
        ui::set_on(g, "italic", all(|r| r.i));
        ui::set_on(g, "underline", all(|r| r.u));
        ui::set_on(g, "strike", all(|r| r.strike));
        ui::set_on(g, "superscript", all(|r| r.va == 1));
        ui::set_on(g, "subscript", all(|r| r.va == 2));
        ui::set_on(g, "small-caps", all(|r| r.small_caps));
        ui::set_on(g, "hidden", all(|r| r.hidden));
        ui::set_on(g, "show-hidden", v.show_hidden.get());
        ui::set_on(g, "track", e.track);
        ui::set_on(g, "show-changes", v.show_changes.get());
        let p = e.para(&e.range().0.at).unwrap_or_default();
        let look = e.doc.looks.of(&p);
        let own = p.style_id.as_deref().and_then(|i| i.strip_prefix("VofficeCustom:"));
        let name = own.map_or_else(|| t(STYLES.iter().find(|s| s.0 == p.style).map_or("Body text", |s| s.2)), Into::into);
        let name = &*name;
        if self.style.label().as_deref() != Some(name) {
            self.style.set_label(name);
        }
        let id = own.map_or_else(|| STYLES.iter().find(|s| s.0 == p.style).map_or("body", |s| s.1).to_string(), |n| format!("own:VofficeCustom:{n}"));
        ui::set_choice(g, "style", &id);
        ui::set_on(g, "bullets", p.style == PStyle::Bullet);
        ui::set_on(g, "numbers", p.style == PStyle::Number);
        let align = e.side();
        ui::set_on(g, "right-to-left", e.is_right_to_left());
        ui::set_choice(g, "align", &align.to_string());
        let icon = ["format-justify-left-symbolic", "format-justify-center-symbolic", "format-justify-right-symbolic", "format-justify-fill-symbolic"][align.clamp(0, 3) as usize];
        if self.align.icon_name().as_deref() != Some(icon) {
            self.align.set_icon_name(icon);
        }
        ui::set_choice(g, "line", &p.line.map_or("0".into(), |l| l.to_string()));
        let first = l.first().and_then(|r| r.font.clone());
        let one = l.iter().all(|r| r.font == first);
        self.font.show(if one { first.as_deref().unwrap_or(&look.font) } else { "" });
        let size = commands::size_now(&e);
        let same = l.iter().all(|r| (if r.size > 0.0 { r.size } else { look.size_pt }) == size);
        self.size.show(same.then_some(size));
        self.table.set_visible(e.cell().is_some());
        self.review.set_visible(e.track || e.doc.has_revisions());
        drop(e);
        self.picture.set_visible(v.selected_object().is_some_and(|i| v.ed.borrow().doc.paras[i].image.is_some()));
    }
}
