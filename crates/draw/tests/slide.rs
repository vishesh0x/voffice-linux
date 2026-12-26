//! Where the text and the tables of slides go.

use documents_core::slides::model::{SCell, SLine, SPara, SShape, STable};
use std::sync::Arc;
use voffice_draw::slide_text as st;

fn line(t: &str, f: impl FnOnce(&mut SPara)) -> SLine {
    let mut p = SPara::default();
    f(&mut p);
    SLine { text: t.into(), size_pt: 18.0, para: Some(Box::new(p)), ..Default::default() }
}

fn shape(lines: Vec<SLine>) -> SShape {
    SShape { lines, insets: vec![0.0; 4], anchor: 0, wrap: true, text_fit: 0, ..Default::default() }
}

#[test]
fn a_click_on_each_letter_finds_that_letter() {
    let sh = shape(vec![line("First words", |_| {}), line("Größe und Maß", |p| p.margin = 30.0)]);
    let l = st::text_lines(&sh, 400.0, 200.0);
    assert_eq!(l.len(), 2);
    assert!((l[0].x - 0.0).abs() < 0.5 && (l[1].x - 30.0).abs() < 0.5 && l[1].y >= l[0].y + l[0].h - 0.5);
    for (i, k) in l.iter().enumerate() {
        let w = sh.lines[i].words();
        for (b, ch) in w.char_indices() {
            let (a, n) = (k.caret(b), k.caret(b + ch.len_utf8()));
            assert_eq!(st::text_at(&l, a.0 + (n.0 - a.0) * 0.3, a.1 + a.2 / 2.0), (i, b), "{ch:?}");
        }
    }
}

#[test]
fn the_text_stands_at_the_top_the_middle_or_the_bottom() {
    let top = |a: i32| st::text_lines(&SShape { anchor: a, ..shape(vec![line("One", |_| {})]) }, 200.0, 200.0)[0].y;
    let h = st::text_lines(&shape(vec![line("One", |_| {})]), 200.0, 200.0)[0].h;
    assert!(top(0).abs() < 0.5 && (top(1) - (200.0 - h) / 2.0).abs() < 1.0 && (top(2) - (200.0 - h)).abs() < 1.0);
}

#[test]
fn right_to_left_text_starts_at_the_right() {
    let l = st::text_lines(&shape(vec![SLine { align: 2, ..line("שלום", |p| p.rtl = true) }]), 300.0, 100.0);
    assert!(l[0].caret(0).0 > 250.0, "{:?}", l[0].caret(0));
}

#[test]
fn a_covered_cell_of_a_table_is_not_drawn() {
    let cell = |t: &str, span| SCell { lines: vec![line(t, |_| {})], span, fill: Some(documents_core::slides::style::Fill::Solid(0xFF00_00FF)), ..Default::default() };
    let t = STable { cols: vec![50.0, 50.0], rows: vec![40.0], cells: vec![vec![SCell { fill: None, ..cell("", (1, 1)) }, cell("x", (0, 0))]], rtl: false, back: None };
    let sh = SShape { w: 100.0, h: 40.0, grid: Some(Arc::new(t)), ..Default::default() };
    let deck = documents_core::slides::model::Deck { w_pt: 100.0, h_pt: 40.0, ..Default::default() };
    let mut s = cairo::ImageSurface::create(cairo::Format::ARgb32, 100, 40).unwrap();
    {
        let cr = cairo::Context::new(&s).unwrap();
        voffice_draw::slide::shape(&cr, &deck, &Default::default(), &sh, 100.0, 40.0);
    }
    s.flush();
    assert!(s.data().unwrap().iter().all(|b| *b == 0));
}

/// PowerPoint makes a line 1.2 times as high as its letters, whatever the font.
#[test]
fn lines_of_a_presentation_are_even() {
    let two = |spacing: f32, font: &str| {
        let l = SLine { spacing, font: Some(font.into()), ..line("One", |p| p.even = true) };
        st::text_lines(&shape(vec![l.clone(), l]), 300.0, 200.0)
    };
    for font in ["DejaVu Sans", "Liberation Serif"] {
        for spacing in [0.8f32, 1.0, 1.5] {
            let l = two(spacing, font);
            let (step, foot) = (l[1].y - l[0].y, l[0].y + f64::from(l[0].layout.baseline()) / f64::from(pango::SCALE));
            let s = f64::from(spacing);
            assert!((step - 21.6 * s).abs() < 0.2, "{font} {spacing}: {step}");
            assert!((foot - 18.0 * (1.0 + 1.2 * (s - 1.0))).abs() < 0.2, "{font} {spacing}: {foot}");
        }
    }
}

/// A text that its file shrinks takes whole points, keeps the space between paragraphs and does not count empty ends.
#[test]
fn a_text_shrinks_to_its_box_without_its_empty_end() {
    let lines = |n: usize, empty: usize| {
        let mut l: Vec<SLine> = (0..n).map(|_| SLine { size_pt: 32.0, space_before: 8.0, ..line("One", |_| {}) }).collect();
        l.extend((0..empty).map(|_| SLine { size_pt: 32.0, ..line("", |_| {}) }));
        SShape { text_fit: 1, ..shape(l) }
    };
    let a = st::text_lines(&lines(12, 0), 600.0, 360.0);
    let b = st::text_lines(&lines(12, 4), 600.0, 360.0);
    assert!((a[11].y - b[11].y).abs() < 0.01 && a[11].y + a[11].h <= 360.5, "{} {}", a[11].y, b[11].y);
    // One point more does not fit.
    let one = a[0].h / (a[0].h / 1.2).round().max(1.0);
    assert!(a[11].y + a[11].h + 12.0 * one > 355.0);
    assert!((a[1].y - a[0].y - a[0].h - 8.0).abs() < 0.01);
}
