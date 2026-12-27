//! Lays out and draws every fixture of the core, and checks the answers that the editors need.

use std::path::{Path, PathBuf};
use voffice_draw::export::{self, DeckPages, DocPages, Pages, SheetPages};
use voffice_draw::word::{Addr, Layouter, Pos, View};
use voffice_files::{open, Content};

fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { files(&p, out) } else { out.push(p) }
    }
}

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../core/rust/core/tests/fixtures")
}

/// The tests run on threads of one program, and fontconfig has one list of fonts for all of them. A test that draws holds
/// this, as the threads of the app do, so that the list does not grow while Pango reads it.
fn drawing() -> std::sync::MutexGuard<'static, ()> {
    voffice_draw::fonts::LIST.lock().unwrap_or_else(|e| e.into_inner())
}

#[test]
fn every_fixture_makes_a_pdf_with_its_pages() {
    let _list = drawing();
    let mut all = Vec::new();
    files(&fixtures(), &mut all);
    let mut made = 0;
    for p in all {
        let Ok((content, _)) = open(&p, None) else { continue };
        let mut pages: Box<dyn Pages> = match content {
            Content::Word(d) => Box::new(DocPages::new(&d)),
            Content::Sheet(w) => {
                let n = w.book.sheets.len();
                Box::new(SheetPages::new(w.book, &(0..n).collect::<Vec<_>>()))
            }
            Content::Slides(mut d) => Box::new(DeckPages::new(d.deck(), true)),
            _ => continue,
        };
        let n = pages.count();
        assert!(n > 0, "{p:?} has no pages");
        let bytes = export::pdf(pages.as_mut(), "x").unwrap();
        assert_eq!(documents_core::pdf::page_count(&bytes).unwrap(), n, "{p:?}");
        made += 1;
    }
    assert!(made > 40, "only {made} files were drawn");
}

#[test]
fn a_caret_goes_to_each_letter_and_back() {
    let _list = drawing();
    for name in ["complex/complex.docx", "corpus/report.docx", "corpus/hf-notes.odt", "text/rtl-emoji.txt"] {
        let (Content::Word(d), _) = open(&fixtures().join(name), None).unwrap() else { panic!() };
        let l = Layouter::default().run(&d, View { show_changes: true, ..Default::default() }, None);
        let mut checked = 0;
        for (i, p) in d.paras.iter().enumerate().filter(|(_, p)| !p.is_block()) {
            let t = p.text();
            for (off, ch) in t.char_indices() {
                let pos = Pos::new(Addr::body(i), off);
                let c = l.caret(pos).unwrap_or_else(|| panic!("{name}: no place for {pos:?}"));
                assert!(c.h > 0.0 && c.page < l.pages.len());
                // A point inside the letter finds a place at the letter, in text of one direction.
                let next = l.caret(Pos::new(Addr::body(i), off + ch.len_utf8())).unwrap();
                if t.chars().all(|c| c < '\u{590}') && ch.is_ascii_alphanumeric() && next.y == c.y && next.x > c.x + 0.5 {
                    let h = l.hit(c.page, c.x + (next.x - c.x) * 0.2, c.y + c.h / 2.0).unwrap();
                    assert_eq!(h.pos, pos, "{name}: {t:?}");
                    checked += 1;
                }
            }
        }
        assert!(checked > 0 || name.starts_with("text"), "{name}");
    }
}

#[test]
fn down_from_the_start_visits_every_page_and_up_comes_back() {
    let _list = drawing();
    let (Content::Word(d), _) = open(&fixtures().join("complex/complex.docx"), None).unwrap() else { panic!() };
    let l = Layouter::default().run(&d, View { show_changes: true, ..Default::default() }, None);
    let mut pos = Pos::default();
    let mut pages = std::collections::BTreeSet::new();
    let mut steps = 0;
    while let Some(n) = l.vertical(pos, true, 100.0) {
        assert_ne!(n, pos);
        pos = n;
        pages.insert(l.caret(pos).unwrap().page);
        steps += 1;
        assert!(steps < 5000, "the caret goes round in a circle");
    }
    assert_eq!(pos.at.para, d.paras.len() - 1);
    // Pages with only a picture have no line for the caret.
    assert!(pages.len() + 2 >= l.pages.len(), "{} of {} pages", pages.len(), l.pages.len());
    let mut back = 0;
    while let Some(n) = l.vertical(pos, false, 100.0) {
        pos = n;
        back += 1;
        assert!(back < 5000);
    }
    assert_eq!(pos.at.para, 0);
}

#[test]
fn a_budget_stops_the_layout_and_the_next_run_goes_on() {
    let _list = drawing();
    use documents_core::doc::{Doc, Looks, PStyle, Para};
    let ps = (0..20_000).map(|i| Para::text_para(PStyle::Body, &format!("Paragraph {i} with some words in it."))).collect();
    let d = Doc::new(ps, Looks::default_looks());
    let mut l = Layouter::default();
    let v = View { show_changes: true, ..Default::default() };
    let mut runs = 0;
    loop {
        let r = l.run(&d, v, Some(std::time::Duration::from_millis(60)));
        runs += 1;
        assert!(!r.pages.is_empty());
        if r.done {
            assert!(r.pages.len() > 400);
            break;
        }
        assert!(runs < 500);
    }
    assert!(runs > 1);
}

/// A font that a file carries is used at once, by the name that the file has for it, also after other text was laid out.
#[test]
fn a_font_inside_a_file_is_used() {
    use pango::prelude::*;
    use voffice_draw::fonts;
    let shown = || {
        let l = fonts::layout("Words", &fonts::desc(Some("Voffice Test Face"), 20.0, false, true));
        l.line_readonly(0).unwrap().runs()[0].item().analysis().font().describe().family().unwrap().to_string()
    };
    assert_ne!(shown(), "Voffice Test Face");
    let data = documents_core::font_file::from_eot(&std::fs::read(fixtures().join("josefin-sans-italic.fntdata")).unwrap()).unwrap();
    let list = [documents_core::doc::DocFont { family: "Voffice Test Face".into(), bold: false, italic: true, data }];
    let cache = std::env::temp_dir().join(format!("voffice-font-test-{}", std::process::id()));
    assert!(fonts::add_embedded(&list, &cache));
    assert!(!fonts::add_embedded(&list, &cache), "a font is added once");
    assert_eq!(shown(), "Voffice Test Face");
    std::fs::remove_dir_all(&cache).unwrap();
}

#[test]
fn hidden_text_takes_no_place_until_it_is_shown() {
    let _list = drawing();
    use documents_core::doc::{Doc, Looks, PStyle, Para, Run};
    let hid = |s: &str| Run { hidden: true, ..Run::plain(s) };
    let line = |runs: Vec<Run>, hidden: bool| Para { hidden, ..Para::new(PStyle::Body, runs) };
    let with = Doc::new(vec![line(vec![Run::plain("Price: "), hid("cost 40 "), Run::plain("100")], false), line(vec![hid("secret")], true), line(vec![Run::plain("end")], false)], Looks::default_looks());
    let without = Doc::new(vec![line(vec![Run::plain("Price: 100")], false), line(vec![Run::plain("end")], false)], Looks::default_looks());
    let place = |d: &Doc, v: View, para: usize, off: usize| Layouter::default().run(d, v, None).caret(Pos::new(Addr::body(para), off)).map(|c| (c.x.round(), c.y.round()));
    let v = View::default();
    assert_eq!(place(&with, v, 0, "Price: cost 40 100".len()), place(&without, v, 0, "Price: 100".len()));
    assert_eq!(place(&with, v, 2, 3), place(&without, v, 1, 3));
    assert_eq!(place(&with, v, 1, 2), None);
    let all = View { show_hidden: true, ..v };
    assert!(place(&with, all, 1, 2).is_some() && place(&with, all, 2, 3) != place(&with, v, 2, 3));
}
