//! Draws the pages of a file to PNG pictures, to look at the drawing without the app:
//! `cargo run -p voffice-draw --example render -- file.docx out-folder [scale]`

use std::path::Path;
use voffice_draw::word::{paint, Layouter, View};
use voffice_files::{open, Content};

fn save(out: &Path, name: &str, w: f64, h: f64, k: f64, f: impl FnOnce(&cairo::Context)) {
    let s = cairo::ImageSurface::create(cairo::Format::ARgb32, (w * k) as i32, (h * k) as i32).unwrap();
    let cr = cairo::Context::new(&s).unwrap();
    cr.scale(k, k);
    f(&cr);
    drop(cr);
    s.write_to_png(&mut std::fs::File::create(out.join(name)).unwrap()).unwrap();
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    voffice_draw::meta::init();
    let out = Path::new(&a[2]);
    let k: f64 = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(out).unwrap();
    let t = std::time::Instant::now();
    let (content, _) = open(Path::new(&a[1]), None).unwrap();
    println!("read in {:?}", t.elapsed());
    voffice_draw::fonts::add_embedded(content.fonts(), &out.join("fonts"));
    match content {
        Content::Word(d) => {
            let mut l = Layouter::default();
            let t = std::time::Instant::now();
            let p = l.run(&d, View { show_changes: true, ..Default::default() }, None);
            println!("{} pages in {:?}", p.pages.len(), t.elapsed());
            let t = std::time::Instant::now();
            l.run(&d, View { show_changes: true, ..Default::default() }, None);
            println!("again in {:?}", t.elapsed());
            for i in 0..p.pages.len().min(12) {
                let (w, h) = p.size(i);
                save(out, &format!("p{}.png", i + 1), w, h, k, |cr| paint::page(cr, &d, &p, i));
            }
        }
        Content::Sheet(w) => {
            use documents_core::sheet_grid::View;
            use voffice_draw::sheet::{self, Look, Painter};
            for i in 0..w.book.sheets.len() {
                let t = std::time::Instant::now();
                let g = sheet::grid(&w.book.sheets[i]);
                let v = View { x: 0.0, y: 0.0, w: 1200.0, h: 700.0, zoom: k, headers: true };
                let mut p = Painter::default();
                save(out, &format!("s{}.png", i + 1), v.w, v.h, 1.0, |cr| {
                    p.paint(cr, &w.book, i, &g, &v, &Look::PRINT);
                    p.headers(cr, &w.book.sheets[i], &g, &v, &Look::PRINT, 0xFFC4_421A, &|_| 0, &|_| 0);
                });
                println!("sheet {} in {:?}", i + 1, t.elapsed());
            }
        }
        Content::Slides(mut f) => {
            let d = f.deck();
            for (i, s) in d.slides.iter().enumerate().take(24) {
                let (w, h) = (f64::from(d.w_pt), f64::from(d.h_pt));
                save(out, &format!("s{:02}.png", i + 1), w, h, k, |cr| voffice_draw::slide::slide(cr, &d, s, w, h));
            }
            println!("{} slides in {:?}", d.slides.len(), t.elapsed());
        }
        _ => println!("nothing to draw here"),
    }
}
