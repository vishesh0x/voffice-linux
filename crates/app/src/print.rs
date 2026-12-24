//! Printing with the system's print dialog. The pages are drawn by the same code as on the screen.

use adw::prelude::*;
use std::cell::RefCell;
use voffice_draw::export::Pages;

pub fn run(win: &adw::ApplicationWindow, pages: Box<dyn Pages>, name: &str) {
    let op = gtk::PrintOperation::new();
    op.set_job_name(name);
    op.set_unit(gtk::Unit::Points);
    op.set_use_full_page(true);
    op.set_embed_page_setup(true);
    op.set_n_pages(pages.count() as i32);
    let paper = |(w, h): (f64, f64)| {
        let s = gtk::PageSetup::new();
        let (a, b) = (w.min(h), w.max(h));
        let known = ["iso_a4", "na_letter", "na_legal", "iso_a3", "iso_a5"].iter().map(|n| gtk::PaperSize::new(Some(n))).find(|p| (p.width(gtk::Unit::Points) - a).abs() < 3.0 && (p.height(gtk::Unit::Points) - b).abs() < 3.0);
        s.set_paper_size(&known.unwrap_or_else(|| gtk::PaperSize::new_custom("voffice", "Page of the document", a, b, gtk::Unit::Points)));
        s.set_orientation(if w > h { gtk::PageOrientation::Landscape } else { gtk::PageOrientation::Portrait });
        s
    };
    op.set_default_page_setup(Some(&paper(pages.size(0))));
    let pages = std::rc::Rc::new(RefCell::new(pages));
    let p = pages.clone();
    op.connect_request_page_setup(move |_, _, n, setup| {
        let (w, h) = p.borrow().size(n as usize);
        setup.set_orientation(if w > h { gtk::PageOrientation::Landscape } else { gtk::PageOrientation::Portrait });
    });
    op.connect_draw_page(move |_, ctx, n| {
        let cr = ctx.cairo_context();
        let mut p = pages.borrow_mut();
        let (w, h) = p.size(n as usize);
        // A slide or a page of another size fits the paper.
        let k = (ctx.width() / w).min(ctx.height() / h);
        let k = if (k - 1.0).abs() < 0.02 { 1.0 } else { k };
        cr.translate(((ctx.width() - w * k) / 2.0).max(0.0), ((ctx.height() - h * k) / 2.0).max(0.0));
        cr.scale(k, k);
        p.draw(&cr, n as usize);
    });
    if let Err(e) = op.run(gtk::PrintOperationAction::PrintDialog, Some(win)) {
        let win = win.clone();
        gtk::glib::spawn_future_local(async move {
            crate::ui::tell(&win, "The document did not print", &e.to_string()).await;
        });
    }
}
