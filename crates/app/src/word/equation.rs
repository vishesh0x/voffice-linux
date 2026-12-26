//! The dialog for an equation: a line of words such as `\frac{a}{b}`, buttons that write them, and the equation as it will be.

use super::WordView;
use crate::i18n::t;
use crate::ui;
use adw::prelude::*;
use std::rc::Rc;
use voffice_draw::ink::Ink;
use voffice_draw::word::{equation, equation_layout};

/// The label of a button, its name, and what it writes. `▫` is the place for what comes next, or for the selected part.
type Piece = (&'static str, &'static str, &'static str);

const SHAPES: [Piece; 14] = [
    ("a⁄b", "Fraction", "\\frac{▫}{}"),
    ("√", "Square root", "\\sqrt{▫}"),
    ("ⁿ√", "Root", "\\sqrt[n]{▫}"),
    ("x²", "Power", "▫^{2}"),
    ("xₙ", "Index", "▫_{n}"),
    ("∑", "Sum", "\\sum_{i=1}^{n} ▫"),
    ("∏", "Product", "\\prod_{i=1}^{n} ▫"),
    ("∫", "Integral", "\\int_{a}^{b} ▫ \\, dx"),
    ("lim", "Limit", "\\lim_{x \\to \\infty} ▫"),
    ("( )", "Brackets that grow", "\\left( ▫ \\right)"),
    ("|x|", "Absolute value", "\\left| ▫ \\right|"),
    ("[ ]", "Matrix", "\\begin{pmatrix} ▫ & b \\\\ c & d \\end{pmatrix}"),
    ("{", "Cases", "\\begin{cases} ▫ & x > 0 \\\\ b & x \\le 0 \\end{cases}"),
    ("v⃗", "Vector", "\\vec{▫}"),
];

const SIGNS: [Piece; 28] = [
    ("α", "alpha", "\\alpha "), ("β", "beta", "\\beta "), ("γ", "gamma", "\\gamma "), ("δ", "delta", "\\delta "), ("ε", "epsilon", "\\epsilon "), ("θ", "theta", "\\theta "), ("λ", "lambda", "\\lambda "),
    ("μ", "mu", "\\mu "), ("π", "pi", "\\pi "), ("σ", "sigma", "\\sigma "), ("φ", "phi", "\\varphi "), ("ω", "omega", "\\omega "), ("Δ", "Delta", "\\Delta "), ("Ω", "Omega", "\\Omega "),
    ("±", "Plus or minus", "\\pm "), ("×", "Times", "\\times "), ("·", "Dot", "\\cdot "), ("÷", "Divided by", "\\div "), ("≠", "Not equal", "\\ne "), ("≈", "About equal", "\\approx "), ("≤", "At most", "\\le "),
    ("≥", "At least", "\\ge "), ("→", "Arrow", "\\to "), ("⇒", "It follows", "\\Rightarrow "), ("∞", "Infinity", "\\infty "), ("∂", "Partial derivative", "\\partial "), ("∈", "Is in", "\\in "), ("°", "Degree", "^{\\circ}"),
];

/// Puts a piece in the text: around the selected part, with the caret at the place for more.
fn write(b: &gtk::TextBuffer, piece: &str) {
    let (mut from, mut to) = b.selection_bounds().unwrap_or_else(|| {
        let i = b.iter_at_mark(&b.get_insert());
        (i, i)
    });
    let part = b.text(&from, &to, false).to_string();
    let at = from.offset();
    let (before, after) = piece.split_once('▫').unwrap_or((piece, ""));
    b.begin_user_action();
    b.delete(&mut from, &mut to);
    b.insert(&mut from, &format!("{before}{part}{after}"));
    b.end_user_action();
    // An empty place takes the next letters. A place that is full already lets the caret go on behind the piece.
    let next = at + (before.chars().count() + if part.is_empty() { 0 } else { part.chars().count() + after.chars().count() }) as i32;
    b.place_cursor(&b.iter_at_offset(next));
}

pub fn open(v: &Rc<WordView>) {
    let old = v.ed.borrow().equation();
    if let Some((a, b, _)) = &old {
        let mut e = v.ed.borrow_mut();
        e.select(*a, *b);
        drop(e);
        v.canvas.queue_draw();
    }
    let first = old.as_ref().map(|o| o.2.clone()).unwrap_or_default();
    let d = adw::Dialog::builder().title(&*t("Equation")).content_width(560).build();

    let text = gtk::TextView::builder().monospace(true).wrap_mode(gtk::WrapMode::WordChar).accepts_tab(false).top_margin(10).bottom_margin(10).left_margin(12).right_margin(12).build();
    ui::name(&text, "The equation in words");
    text.buffer().set_text(&first);
    let entry = gtk::ScrolledWindow::builder().child(&text).min_content_height(84).hscrollbar_policy(gtk::PolicyType::Never).build();
    entry.add_css_class("card");

    let view = gtk::DrawingArea::builder().content_height(130).hexpand(true).accessible_role(gtk::AccessibleRole::Img).build();
    let paper = gtk::Frame::builder().child(&view).build();
    paper.add_css_class("equation-paper");
    let b = text.buffer();
    view.set_draw_func(move |_, cr, w, h| {
        let src = b.text(&b.start_iter(), &b.end_iter(), false).replace('\n', " ");
        if src.trim().is_empty() {
            return;
        }
        let mut l = equation_layout(&src, 26.0);
        let (w, h) = (f64::from(w) - 24.0, f64::from(h) - 16.0);
        let tall = f64::from(l.ascent + l.descent);
        let k = (w / f64::from(l.width.max(1.0))).min(h / tall.max(1.0)).min(1.0);
        if k < 1.0 {
            l = equation_layout(&src, (26.0 * k) as f32);
        }
        cr.saved(|cr| {
            cr.translate(12.0 + (w - f64::from(l.width)) / 2.0, 8.0 + (h - f64::from(l.ascent + l.descent)) / 2.0);
            equation(cr, &l, 0xFF1A_1917);
        });
    });
    let fault = gtk::Label::builder().xalign(0.0).wrap(true).css_classes(["words"]).build();

    let palette = |list: &[Piece], class: &str| {
        let f = gtk::FlowBox::builder().selection_mode(gtk::SelectionMode::None).min_children_per_line(4).max_children_per_line(14).column_spacing(4).row_spacing(4).homogeneous(true).build();
        for (label, name, piece) in list.iter().copied() {
            let b = gtk::Button::builder().label(label).tooltip_text(&*t(name)).focus_on_click(false).build();
            b.add_css_class(class);
            ui::name(&b, name);
            let text = text.clone();
            b.connect_clicked(move |_| {
                write(&text.buffer(), piece);
                text.grab_focus();
            });
            f.append(&b);
        }
        f
    };
    let put = gtk::Button::builder().label(&*t(if old.is_some() { "Change" } else { "Insert" })).css_classes(["suggested-action"]).build();
    let look = {
        let (view, fault, put, b) = (view.clone(), fault.clone(), put.clone(), text.buffer());
        move || {
            let src = b.text(&b.start_iter(), &b.end_iter(), false).replace('\n', " ");
            let l = equation_layout(&src, 26.0);
            fault.set_label(&l.warnings.iter().map(|w| w.replace("unknown command", &t("Voffice does not know"))).collect::<Vec<_>>().join(", "));
            fault.set_visible(!l.warnings.is_empty());
            put.set_sensitive(!src.trim().is_empty());
            view.update_property(&[gtk::accessible::Property::Label(&documents_core::docs::math::to_linear_text(&documents_core::docs::math::parse(&src)))]);
            view.queue_draw();
        }
    };
    look();
    text.buffer().connect_changed(move |_| look());

    let all = gtk::Box::new(gtk::Orientation::Vertical, 12);
    for m in [gtk::Widget::set_margin_start, gtk::Widget::set_margin_end, gtk::Widget::set_margin_bottom, gtk::Widget::set_margin_top] {
        m(all.upcast_ref(), 14);
    }
    all.append(&paper);
    all.append(&entry);
    all.append(&fault);
    all.append(&palette(&SHAPES, "math-button"));
    all.append(&palette(&SIGNS, "math-button"));
    let help = gtk::Label::builder().label(&*t("Write as in LaTeX: x^2, a_1, \\frac{a}{b}, \\sqrt{x}, \\alpha. Select a part and press a button to put it inside.")).wrap(true).xalign(0.0).css_classes(["words"]).build();
    all.append(&help);

    let bar = adw::HeaderBar::builder().show_end_title_buttons(false).show_start_title_buttons(false).build();
    let cancel = gtk::Button::builder().label(&*t("Cancel")).build();
    bar.pack_start(&cancel);
    bar.pack_end(&put);
    let tv = adw::ToolbarView::new();
    tv.add_top_bar(&bar);
    tv.set_content(Some(&gtk::ScrolledWindow::builder().child(&all).hscrollbar_policy(gtk::PolicyType::Never).propagate_natural_height(true).build()));
    d.set_child(Some(&tv));
    d.set_focus(Some(&text));
    let weak = d.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(d) = weak.upgrade() {
            d.close();
        }
    });
    let done = {
        let (me, d, b) = (Rc::downgrade(v), d.downgrade(), text.buffer());
        Rc::new(move || {
            let src = b.text(&b.start_iter(), &b.end_iter(), false).replace('\n', " ");
            let (Some(v), Some(d)) = (me.upgrade(), d.upgrade()) else { return };
            if src.trim().is_empty() {
                return;
            }
            v.edit(|e| e.insert_equation(&src));
            d.close();
            v.canvas.grab_focus();
        })
    };
    let k = gtk::EventControllerKey::new();
    let go = done.clone();
    k.connect_key_pressed(move |_, key, _, _| {
        // One equation is one line.
        let enter = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter);
        if enter {
            go();
        }
        enter.into()
    });
    text.add_controller(k);
    put.connect_clicked(move |_| done());
    d.present(Some(&v.canvas));
}
