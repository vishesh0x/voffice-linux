//! Where the layout puts text, tables and headers, as other word processors do.

use documents_core::doc::geo::{Art, Drawing, Float, Geo, HfBody, LineRule, ListLevel, ListShape, Part, Spot, TablePlace, TextFrame, Wrap};
use documents_core::doc::{Doc, Looks, PStyle, Para, Run, Table};
use documents_core::slides::model::SShape;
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
    HfBody { footer, kind: 0, section: 0, text: t.into(), paras: ps }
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

fn thing(w: f32, h: f32, x: Spot, y: Spot, wrap: Wrap) -> Float {
    let part = Part { shape: SShape { w: 1.0, h: 1.0, geom: "rect".into(), fill: Some(-1), ..Default::default() }, ..Default::default() };
    Float { art: Art::Shapes(Arc::new(Drawing { parts: vec![part], ..Default::default() })), w, h, x, y, behind: false, wrap, room: [0.0; 4], kept: None }
}

/// The left edge and the width of each line of a paragraph.
fn spans(l: &DocLayout, para: usize) -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    for it in l.pages.iter().flat_map(|p| &p.items) {
        if let Item::Text { para: p, lay, first, end, x, y, .. } = it {
            if *p == para {
                let top = lay.lines[*first].top;
                out.extend(lay.lines[*first..*end].iter().map(|k| (x + lay.x + k.x, k.width, y + k.top - top)));
            }
        }
    }
    out
}

#[test]
fn text_goes_beside_a_square_object_and_under_a_top_and_bottom_one() {
    let words = "words that go on ".repeat(60);
    let at = |by: f32| Spot { from: 2, by, align: 0 };
    let mut p = text(&words);
    p.set_floats(vec![thing(200.0, 60.0, at(0.0), at(0.0), Wrap::Square)]);
    let d = doc(vec![p]);
    let left = f64::from(d.looks.page.left);
    let s = spans(&lay(&d), 0);
    let top = s[0].2;
    for (x, _, y) in &s {
        let want = if *y < top + 60.0 - 0.1 { left + 200.0 } else { left };
        assert!((x - want).abs() < 0.5, "a line at {y} starts at {x}");
    }
    let mut p = text(&words);
    p.set_floats(vec![thing(200.0, 60.0, at(0.0), at(0.0), Wrap::TopBottom)]);
    let d = doc(vec![p]);
    let s = spans(&lay(&d), 0);
    assert!(s[0].2 >= f64::from(d.looks.page.top) + 59.9 && (s[0].0 - left).abs() < 0.5, "{:?}", s[0]);
}

#[test]
fn an_object_on_the_page_moves_the_text_before_its_paragraph_too() {
    let mut last = text("The last paragraph has the object");
    last.set_floats(vec![thing(300.0, 100.0, Spot { from: 1, by: 0.0, align: 1 }, Spot { from: 1, by: 0.0, align: 1 }, Wrap::Square)]);
    let d = doc(vec![text("First"), text("Second"), last]);
    let l = lay(&d);
    assert!((spans(&l, 0)[0].0 - f64::from(d.looks.page.left) - 300.0).abs() < 0.5);
    assert_eq!(l.pages[0].floats.len(), 1);
}

#[test]
fn a_frame_stands_at_its_place_and_the_next_paragraph_beside_it() {
    let frame = TextFrame { x: Spot { from: 1, by: 0.0, align: 3 }, y: Spot { from: 2, by: 0.0, align: 0 }, ..Default::default() };
    let l = lay(&doc(vec![geo(text("12"), |g| g.frame = Some(frame)), geo(text("13"), |g| g.frame = Some(frame)), text("Text")]));
    let (a, b, c) = (spans(&l, 0)[0], spans(&l, 1)[0], spans(&l, 2)[0]);
    let page = &l.pages[0].setup;
    assert!((a.0 + a.1 - f64::from(page.w - page.right)).abs() < 1.5, "{a:?}");
    assert!(b.2 > a.2 + 5.0 && (c.2 - f64::from(page.top)).abs() < 0.1 && (c.0 - f64::from(page.left)).abs() < 0.1, "{b:?} {c:?}");
}

#[test]
fn tables_in_tables_far_down_show_their_text() {
    let mut p = text("Deep");
    for _ in 0..20 {
        let mut t = Table::new(vec![vec![String::new()]], true, None);
        t.rich = vec![((0, 0), vec![p])];
        p = text("");
        p.table = Some(t);
    }
    fn words(list: &[voffice_draw::word::Block]) -> usize {
        list.iter()
            .map(|b| match &b.kind {
                BlockKind::Text(p) => usize::from(p.layout.text() == "Deep"),
                BlockKind::Table(t) => t.cells.iter().map(|c| words(&c.blocks)).sum(),
                _ => 0,
            })
            .sum()
    }
    let l = lay(&doc(vec![p]));
    let Item::Row { lay, .. } = &l.pages[0].items[0] else { panic!() };
    assert_eq!(lay.cells.iter().map(|c| words(&c.blocks)).sum::<usize>(), 1);
}

#[test]
fn an_object_in_a_cell_stands_at_the_top_when_it_counts_from_the_end_or_the_middle() {
    // A cell is as high as its text needs: it has no end that an object could count from.
    for align in [2, 3] {
        for from in 0..4 {
            let spot = Spot { from, align, ..Default::default() };
            let p = geo(text("In the cell"), |g| g.floats = vec![thing(60.0, 40.0, Spot::default(), spot, Wrap::Square)]);
            let mut t = Table { rows: vec![vec!["In the cell".into()]], ..Default::default() };
            t.rich = vec![((0, 0), vec![p])];
            let q = Para { table: Some(t), ..Default::default() };
            let l = lay(&doc(vec![q, text("After")]));
            let y = lines(&l, 1)[0];
            assert!(l.pages.len() == 1 && y.1 < 200.0, "{align} {from}: {y:?}");
        }
    }
}

#[test]
fn a_row_of_any_height_ends() {
    let mut p = geo(text("In the cell"), |g| g.floats = vec![thing(60.0, 1e30, Spot::default(), Spot::default(), Wrap::None)]);
    p.before = Some(1e9);
    let mut t = Table { rows: vec![vec!["In the cell".into()]], ..Default::default() };
    t.rich = vec![((0, 0), vec![p])];
    let q = Para { table: Some(t), ..Default::default() };
    let l = lay(&doc(vec![q, text("After")]));
    assert!(l.pages.len() < 60, "{}", l.pages.len());
}

#[test]
fn a_section_that_goes_on_stays_on_the_page_and_its_columns_are_even() {
    let end = |t: &str, cols: i32, on: bool| {
        let mut p = text(t);
        p.section_break = true;
        p.section_page = Some(Arc::new(documents_core::doc::PageSetup { cols, more: on.then(|| "<w:type w:val=\"continuous\"/>".into()), ..Default::default() }));
        p
    };
    let mut ps = vec![end("Title", 1, false)];
    ps.extend((0..11).map(|k| text(&format!("Line {k}"))));
    ps.push(end("Line 11", 2, true));
    ps.push(text("After"));
    let mut d = doc(ps);
    d.looks.page.more = Some("<w:type w:val=\"continuous\"/>".into());
    let l = lay(&d);
    assert_eq!(l.pages.len(), 1);
    let at = |p: usize| lines(&l, p)[0];
    // Six lines on each side, and the next section under both.
    assert_eq!(at(1).1, at(7).1);
    assert!((at(6).1 - at(12).1).abs() < 0.01, "{:?} {:?}", at(6), at(12));
    assert!(at(1).1 > at(0).1 + 5.0 && at(13).1 > at(12).1 + 5.0);
}

/// Tabs that come after the end of a line go on in a new line, and all of the text stays on the page.
#[test]
fn tabs_after_the_end_of_a_line_start_a_new_line() {
    let l = lay(&doc(vec![text(&format!("Name{}Date", "\t".repeat(40)))]));
    let k = lines(&l, 0);
    assert!(k.len() > 1, "{k:?}");
    let page = &l.pages[0].setup;
    assert!(spans(&l, 0).iter().all(|s| s.0 + s.1 <= f64::from(page.w - page.right) + 40.0), "{:?}", spans(&l, 0));
    assert_eq!(lines(&lay(&doc(vec![text("Name\t\t\tDate")])), 0).len(), 1);
}

#[test]
fn lines_from_the_right_stand_at_the_right_and_mirror_their_indents() {
    let p = |rtl: bool, align: i32| {
        let mut p = geo(text("אחת"), |g| (g.rtl, g.left) = (Some(rtl), Some(40.0)));
        (p.align, p.indent) = (align, 40.0);
        p
    };
    let d = doc(vec![p(true, 0), p(true, 2), p(false, 0)]);
    let page = &d.looks.page;
    let (left, right) = (f64::from(page.left), f64::from(page.w - page.right));
    let l = lay(&d);
    let at = |i: usize| spans(&l, i)[0];
    // The indent is at the side where the lines start.
    assert!((at(0).0 + at(0).1 - (right - 40.0)).abs() < 1.0, "{:?} {right}", at(0));
    assert!((at(1).0 - left).abs() < 1.0, "{:?}", at(1));
    assert!((at(2).0 - (left + 40.0)).abs() < 1.0, "{:?}", at(2));
}

#[test]
fn the_columns_of_a_part_of_the_page_stand_beside_each_other() {
    let region = Arc::new(documents_core::doc::Region { cols: 2, gap: 20.0, ..Default::default() });
    let mut ps = vec![text("Before")];
    ps.extend((0..6).map(|k| Para { region: Some(region.clone()), ..text(&format!("Line {k}")) }));
    ps.push(text("After"));
    let l = lay(&doc(ps));
    let (y, x) = (|p: usize| lines(&l, p)[0].1, |p: usize| spans(&l, p)[0].0);
    assert!((y(1) - y(4)).abs() < 0.01 && x(4) > x(1) + 100.0, "{} {}", y(1), y(4));
    assert!(y(7) > y(3) && y(7) > y(6) && (x(7) - x(0)).abs() < 0.01);
}

#[test]
fn pages_have_the_numbers_of_their_section() {
    let mut first = text("Preface");
    first.section_break = true;
    let page = |x: &str| documents_core::doc::PageSetup { more: Some(x.into()), ..Default::default() };
    first.section_page = Some(Arc::new(page("<w:pgNumType w:fmt=\"lowerRoman\" w:start=\"4\"/>")));
    let mut next = text("Text");
    next.page_break = true;
    let mut d = doc(vec![first, text("Chapter"), next]);
    d.looks.page = page("<w:pgNumType w:start=\"1\"/>");
    let l = lay(&d);
    let numbers: Vec<String> = (0..l.pages.len()).map(|p| l.facts(&d, p).number).collect();
    assert_eq!(numbers, ["iv", "1", "2"]);
}
