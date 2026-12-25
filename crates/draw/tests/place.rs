//! Where the layout puts text, tables and headers, as other word processors do.

use documents_core::doc::geo::{Geo, HfBody, LineRule, ListLevel, ListShape, TablePlace};
use documents_core::doc::{Doc, Looks, PStyle, Para, Run, Table};
use std::sync::Arc;
use voffice_draw::word::{Addr, BlockKind, DocLayout, Item, Layouter, Pos, View};

fn doc(ps: Vec<Para>) -> Doc {
    Doc::new(ps, Looks::default_looks())
}

fn lay(d: &Doc) -> DocLayout {
    Layouter::default().run(d, View { show_changes: true, show_hidden: false }, None)
}

fn text(t: &str) -> Para {
    Para::text_para(PStyle::Body, t)
}

fn geo(mut p: Para, f: impl FnOnce(&mut Geo)) -> Para {
    let mut g = Geo::default();
    f(&mut g);
    p.geo = g.packed();
    p
}

fn lines(l: &DocLayout, para: usize) -> Vec<(usize, f64, f64)> {
    let mut out = Vec::new();
    for (n, page) in l.pages.iter().enumerate() {
        for it in &page.items {
            if let Item::Text { para: p, lay, first, end, y, .. } = it {
                if *p == para {
                    let top = lay.lines[*first].top;
                    out.extend(lay.lines[*first..*end].iter().map(|k| (n, y + k.top - top, k.height)));
                }
            }
        }
    }
    out
}

#[test]
fn an_exact_line_height_is_exact_and_a_least_one_only_grows() {
    let ps = [Some(LineRule::Exact(20.0)), Some(LineRule::AtLeast(30.0)), Some(LineRule::AtLeast(2.0)), None].map(|r| geo(text("Words"), |g| g.line = r));
    let l = lay(&doc(ps.to_vec()));
    let h: Vec<f64> = (0..4).map(|i| lines(&l, i)[0].2).collect();
    assert!((h[0] - 20.0).abs() < 0.01 && (h[1] - 30.0).abs() < 0.01, "{h:?}");
    assert!(h[2] > 8.0 && h[2] <= h[3] + 0.01, "{h:?}");
}

#[test]
fn a_list_of_a_file_puts_its_number_and_text_where_the_file_says() {
    let level = ListLevel { left: 28.0, first: -28.0, format: "decimal".into(), text: "%1.".into(), start: 1, ..Default::default() };
    let list = Arc::new(ListShape { levels: vec![level] });
    let item = || {
        let mut p = geo(text("A clause"), |g| g.list = Some(list.clone()));
        p.style = PStyle::Number;
        p
    };
    let l = lay(&doc(vec![item(), item()]));
    for (i, no) in ["1.", "2."].iter().enumerate() {
        let Some(Item::Text { lay, .. }) = l.pages[0].items.get(i) else { panic!() };
        let (label, x) = lay.label.as_ref().unwrap();
        assert_eq!(label.text(), *no);
        assert!(x.abs() < 0.01, "the number starts at {x}");
        assert!((lay.x + lay.lines[0].x - 28.0).abs() < 0.1, "the text starts at {}", lay.x + lay.lines[0].x);
    }
}

#[test]
fn space_over_the_first_paragraph_of_a_page_goes_away() {
    let mut first = text("First");
    first.before = Some(40.0);
    let mut second = first.clone();
    second.page_break = true;
    let mut d = doc(vec![first, second]);
    let top = f64::from(d.looks.page.top);
    d.looks.skip_top = true;
    let l = lay(&d);
    // The first page keeps it, a page after a page break does not.
    assert_eq!((l.pages.len(), lines(&l, 1)[0].0), (2, 1));
    assert!((lines(&l, 0)[0].1 - top - 40.0).abs() < 0.01);
    assert!((lines(&l, 1)[0].1 - top).abs() < 0.01);
    // An old Word file keeps the space there too.
    d.looks.skip_top = false;
    assert!((lines(&lay(&d), 1)[0].1 - top - 40.0).abs() < 0.01);
}

fn body(footer: bool, ps: Vec<Para>, t: &str) -> HfBody {
    HfBody { footer, kind: 0, section: 0, text: t.into(), paras: ps, ..Default::default() }
}

#[test]
fn a_high_header_moves_the_text_down() {
    let mut d = doc(vec![text("Text")]);
    d.looks.page.head_at = 20.0;
    let plain = lines(&lay(&d), 0)[0].1;
    assert!((plain - f64::from(d.looks.page.top)).abs() < 0.01);
    let head: Vec<Para> = (0..12).map(|_| geo(text("Head"), |g| g.line = Some(LineRule::Exact(15.0)))).map(|mut p| { p.after = Some(0.0); p }).collect();
    d.header = ["Head"; 12].join("\n");
    d.hf_bodies.push(body(false, head, &d.header));
    // 20 pt to the header and 12 lines of 15 pt.
    let y = lines(&lay(&d), 0)[0].1;
    assert!((200.0..=201.0).contains(&y), "{y}");
}

#[test]
fn a_row_goes_on_over_pages_between_its_lines() {
    let long = vec!["A line of words"; 90].join("\n");
    let mut t = Table::new(vec![vec!["Left".into(), long]], true, Some(vec![0.3, 0.7]));
    t.place = Some(Arc::new(TablePlace { width: 400.0, pads: [4.0; 4], ..Default::default() }));
    let mut p = text("");
    p.table = Some(t);
    let d = doc(vec![p, text("After")]);
    let l = lay(&d);
    let mut seen = Vec::new();
    for page in &l.pages {
        for it in &page.items {
            let Item::Row { lay, from, h, seen: s, y, closes, .. } = it else { continue };
            assert!(y + h <= f64::from(page.setup.h - page.setup.bottom) + 0.1, "a piece goes over the end of the page");
            assert!(*from <= s.0 + 0.01);
            seen.push(*closes);
            // No line is cut in two.
            for k in lay.cells.iter() {
                let y0 = lay.content_y(k);
                for b in &k.blocks {
                    let BlockKind::Text(q) = &b.kind else { continue };
                    for li in &q.lines {
                        let (a, z) = (y0 + b.y + li.top, y0 + b.y + li.top + li.height);
                        assert!(z <= s.0 + 0.02 || a >= s.1 - 0.02 || (a >= s.0 - 0.02 && z <= s.1 + 0.02), "{a} {z} {s:?}");
                    }
                }
            }
        }
    }
    assert!(seen.len() >= 2 && !seen.last().unwrap() && seen[..seen.len() - 1].iter().all(|c| *c), "{seen:?}");
}

#[test]
fn hidden_text_takes_no_place() {
    let hidden = |t: &str| Run { hidden: true, ..Run::plain(t) };
    let mut whole = Para::new(PStyle::Body, vec![hidden("All of it is hidden")]);
    whole.hidden = true;
    let d = doc(vec![Para::new(PStyle::Body, vec![Run::plain("One "), hidden("secret "), Run::plain("two")]), whole, text("Three")]);
    let l = lay(&d);
    let shown = lay(&doc(vec![text("One two"), text("Three")]));
    assert!(lines(&l, 1).is_empty());
    assert!((lines(&l, 2)[0].1 - lines(&shown, 1)[0].1).abs() < 0.01);
    let x = |l: &DocLayout, off: usize| l.caret(Pos::new(Addr::body(0), off)).unwrap().x;
    assert!((x(&l, "One secret two".len()) - x(&shown, "One two".len())).abs() < 0.6);
}
