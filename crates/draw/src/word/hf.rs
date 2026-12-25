//! The headers and footers of the pages: which one a page shows, how much room it takes, and its paragraphs.

use super::block::{self, Block, Env};
use documents_core::doc::geo::{Art, Drawing, Float, HfBody, Inline};
use std::sync::Arc;
use documents_core::doc::{hf, notes, rich_text, Doc, PageSetup, Para};

/// What a page shows over or under its text.
pub struct Shown<'a> {
    pub text: String,
    /// The header as the file has it, with its pictures and tab stops. None: only `text`.
    pub body: Option<&'a HfBody>,
}

/// The header or the footer of one kind (see [`hf`]) in section `section` (from 0).
pub fn shown(doc: &Doc, footer: bool, kind: i32, section: usize) -> Shown<'_> {
    Shown { body: hf::body_of(doc, footer, kind, section), text: hf::text_of(doc, footer, kind, section).to_string() }
}

fn with_numbers(ps: &[Para], page: usize, pages: usize) -> Vec<Para> {
    let mut out = ps.to_vec();
    for p in &mut out {
        for r in p.runs.iter_mut().filter(|r| r.text.contains('{')) {
            r.text = r.text.replace(notes::PAGES, &pages.to_string()).replace(notes::PAGE, &page.to_string());
        }
        // The text in shapes has page numbers too.
        for r in &mut p.runs {
            if let Some(art) = r.art.as_ref().and_then(|o| numbered(&o.art, page, pages)) {
                r.art = r.art.as_ref().map(|o| Arc::new(Inline { art, ..(**o).clone() }));
            }
        }
        if p.floats().iter().any(|f| numbered(&f.art, page, pages).is_some()) {
            let list = p.floats().iter().map(|f| Float { art: numbered(&f.art, page, pages).unwrap_or_else(|| f.art.clone()), ..f.clone() }).collect();
            p.set_floats(list);
        }
        if let Some(t) = &mut p.table {
            let shown: Vec<bool> = t.rich.iter().map(|((r, c), _)| t.rich_at(*r as usize, *c as usize).is_some()).collect();
            for (((r, c), ps), shown) in t.rich.iter_mut().zip(shown) {
                *ps = with_numbers(ps, page, pages);
                // The plain text of the cell goes with its paragraphs.
                if let Some(text) = t.rows.get_mut(*r as usize).and_then(|row| row.get_mut(*c as usize)).filter(|_| shown) {
                    *text = rich_text(ps);
                }
            }
        }
    }
    out
}

fn numbered(a: &Art, page: usize, pages: usize) -> Option<Art> {
    let Art::Shapes(d) = a else { return None };
    if !d.parts.iter().flat_map(|p| &p.text).any(|p| p.table.is_some() || p.runs.iter().any(|r| r.art.is_some() || r.text.contains('{'))) {
        return None;
    }
    let mut d = Drawing::clone(d);
    for p in &mut d.parts {
        p.text = with_numbers(&p.text, page, pages);
    }
    Some(Art::Shapes(Arc::new(d)))
}

/// Lays out a header or footer for a page. Gives the blocks and their height.
pub fn lay_out(b: &HfBody, setup: &PageSetup, footer: bool, env: Env, page: usize, pages: usize) -> (Vec<Block>, f64) {
    let ps = with_numbers(&b.paras, page, pages);
    let at = |top: f64| {
        let blocks = block::story(&ps, None, f64::from(setup.text_width()), 2000.0, env, 0, Some((setup, top)));
        let h = blocks.last().map_or(0.0, |b| b.y + b.h + b.after);
        (blocks, h)
    };
    if !footer {
        return at(f64::from(setup.head_at));
    }
    // A footer stands on its lower edge, so its height comes first.
    let low = f64::from(setup.h - setup.foot_at);
    let first = at(low);
    let page_places = ps.iter().any(|p| !p.floats().is_empty() || p.geo.as_ref().is_some_and(|g| g.frame.is_some()));
    if page_places { at(low - first.1) } else { first }
}

/// The height of the header and footer of each kind of page (default, first, even) of each section.
pub struct PageHf {
    rooms: Vec<[(f64, f64); 3]>,
}

impl PageHf {
    pub fn new(env: Env) -> PageHf {
        let doc = env.doc;
        let mut rooms = Vec::new();
        // Most sections have the same header, so each one is laid out once.
        let mut known: std::collections::HashMap<(usize, u64), f64> = std::collections::HashMap::new();
        if !doc.hf_bodies.is_empty() {
            for (s, page) in doc.section_pages().iter().enumerate() {
                let width = f64::from(page.text_width());
                let mut room = |footer: bool, kind: i32| {
                    let Some(b) = shown(doc, footer, kind, s).body else { return 0.0 };
                    *known.entry((std::ptr::from_ref(b) as usize, width.to_bits())).or_insert_with(|| lay_out(b, page, footer, env, 1, 1).1)
                };
                rooms.push([hf::DEFAULT, hf::FIRST, hf::EVEN].map(|k| (room(false, k), room(true, k))));
            }
        }
        PageHf { rooms }
    }

    /// The height of the header and of the footer on a page of this kind.
    pub fn room(&self, kind: i32, section: usize) -> (f64, f64) {
        let Some(r) = self.rooms.get(section).or(self.rooms.last()) else { return (0.0, 0.0) };
        r[kind.clamp(0, 2) as usize]
    }
}
